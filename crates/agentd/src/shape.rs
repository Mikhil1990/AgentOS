//! What is in a document: how many headings, tables, notes and so on, and its words (D71). It is
//! read straight from the XML of the office file, without a converter, so a converter cannot hide
//! its own fault. It rather counts too little than too much: what it says is lost is really lost.

use std::collections::HashMap;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Shape {
    pub counts: Counts,
    /// Every word in small letters, with how often it is there.
    pub words: HashMap<String, u32>,
    /// All characters outside ASCII: a PDF needs a font that has them.
    pub signs: std::collections::BTreeSet<char>,
    /// Recorded changes that nobody accepted yet: a PDF shows them, with the deleted text.
    pub edits: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Counts {
    pub headings: u32,
    pub items: u32,
    pub tables: u32,
    pub table_heads: u32,
    pub links: u32,
    pub pictures: u32,
    pub notes: u32,
    pub comments: u32,
    /// Charts and other embedded things.
    pub objects: u32,
    /// Text at the top or bottom of every page.
    pub edges: u32,
    /// Pieces of HTML in a Markdown file.
    pub html: u32,
    pub sheets: u32,
    pub cells: u32,
    pub formulas: u32,
}

impl Counts {
    fn named(&self) -> [(u32, &'static str, &'static str); 14] {
        [
            (self.headings, "heading", "headings"),
            (self.items, "list item", "list items"),
            (self.tables, "table", "tables"),
            (self.table_heads, "table header row", "table header rows"),
            (self.links, "link", "links"),
            (self.pictures, "picture", "pictures"),
            (self.notes, "footnote", "footnotes"),
            (self.comments, "comment", "comments"),
            (self.objects, "chart or embedded object", "charts or embedded objects"),
            (self.edges, "page header or footer", "page headers or footers"),
            (self.html, "piece of HTML", "pieces of HTML"),
            (self.sheets, "sheet", "sheets"),
            (self.cells, "filled cell", "filled cells"),
            (self.formulas, "formula", "formulas"),
        ]
    }

    /// The lines `name number` that `count.lua` writes.
    pub fn from_lines(t: &str) -> Counts {
        let n = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim().parse().ok()).unwrap_or(0);
        Counts { headings: n("headings "), items: n("items "), tables: n("tables "), table_heads: n("heads "), links: n("links "), pictures: n("pictures "), notes: n("notes "), html: n("html "), ..Counts::default() }
    }
}

/// What the new file must hold of the old one.
#[derive(Clone, Copy, PartialEq)]
pub enum Need {
    All,
    /// Only the words: a PDF or plain text does not say what is a heading.
    Words,
}

/// What is in `old` and not in `new`, in words for the user. Empty = nothing was lost.
pub fn lost(old: &Shape, new: &Shape, need: Need) -> Vec<String> {
    let mut out = Vec::new();
    if need == Need::All {
        for ((a, one, many), (b, ..)) in old.counts.named().into_iter().zip(new.counts.named()) {
            match a.saturating_sub(b) {
                0 => {}
                n if n == a => out.push(if a == 1 { format!("the {one}") } else { format!("all {a} {many}") }),
                n => out.push(format!("{n} of {a} {many}")),
            }
        }
    }
    // A PDF can break a word over two lines.
    let run: String = if need == Need::Words { new.words.keys().find(|k| k.starts_with(' ')).cloned().unwrap_or_default() } else { String::new() };
    let mut gone: Vec<(&String, u32)> = old.words.iter().filter(|(w, _)| !w.starts_with(' ')).filter_map(|(w, n)| Some((w, n.checked_sub(*new.words.get(w).unwrap_or(&0)).filter(|n| *n > 0)?))).collect();
    // The number of a note can also stand right before a word.
    gone.retain(|(w, _)| need == Need::All || run.matches(w.as_str()).count() < old.words[*w] as usize);
    if !gone.is_empty() {
        gone.sort();
        let n: u32 = gone.iter().map(|g| g.1).sum();
        let some: Vec<String> = gone.iter().take(8).map(|g| g.0.chars().take(30).collect()).collect();
        out.push(format!("{n} {} ({}{})", if n == 1 { "word" } else { "words" }, some.join(", "), if gone.len() > 8 { ", …" } else { "" }));
    }
    out
}

pub fn words(t: &str, s: &mut Shape) {
    for w in t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        *s.words.entry(w.to_lowercase()).or_insert(0) += 1;
    }
    s.signs.extend(t.chars().filter(|c| !c.is_ascii() && !c.is_control() && !c.is_whitespace()));
}

/// The signs that no font has. `fonts` is the output of `fc-list : charset`: a line for each font,
/// with ranges as `20-7e a0`.
pub fn no_font(s: &Shape, fonts: &str) -> Vec<char> {
    let hex = |h: &str| u32::from_str_radix(h, 16).ok();
    let ranges: Vec<(u32, u32)> = fonts
        .split(|c: char| c.is_whitespace() || c == '=')
        .filter_map(|r| {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            Some((hex(a)?, hex(b)?))
        })
        .collect();
    // Joiners, marks for direction and forms of emoji have no picture of their own; the last range is private.
    let mute = |c: char| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{e000}'..='\u{f8ff}');
    s.signs.iter().copied().filter(|c| !mute(*c) && !ranges.iter().any(|(a, b)| (*a..=*b).contains(&(*c as u32)))).collect()
}

/// For a PDF: the words, and once all letters in one run (its key starts with a space).
pub fn of_pages(t: &str) -> Shape {
    let mut s = Shape::default();
    words(t, &mut s);
    let run: String = t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    s.words.insert(format!(" {run}"), 1);
    s
}

pub fn of_text(t: &str) -> Shape {
    let mut s = Shape::default();
    words(t, &mut s);
    s
}

// ---------- XML ----------

pub enum Tok<'a> {
    /// Name, attributes as written, `<x/>`.
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(String),
}

/// Goes through well-formed XML, as office programs write it.
pub fn xml<'a>(s: &'a str, mut f: impl FnMut(Tok<'a>)) {
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        if i > 0 {
            f(Tok::Text(entities(&rest[..i])));
        }
        rest = &rest[i..];
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let e = r.find("]]>").unwrap_or(r.len());
            f(Tok::Text(r[..e].to_string()));
            rest = r.get(e + 3..).unwrap_or("");
            continue;
        }
        let end = if rest.starts_with("<!--") { rest.find("-->").map(|e| e + 2) } else { tag_end(rest) };
        let Some(end) = end else { return };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(n) = tag.strip_prefix('/') {
            f(Tok::Close(n.trim()));
            continue;
        }
        let (tag, closed) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
        let n = tag.find(|c: char| c.is_whitespace()).unwrap_or(tag.len());
        f(Tok::Open(&tag[..n], &tag[n..], closed));
    }
}

/// The `>` that ends a tag; one inside a quoted value does not.
pub fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    s.bytes().enumerate().find_map(|(i, b)| {
        match (quote, b) {
            (None, b'>') => return Some(i),
            (None, b'"' | b'\'') => quote = Some(b),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
        None
    })
}

pub fn entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e < 12);
        let c = end.and_then(|e| match &rest[1..e] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => char::from_u32(match n.strip_prefix("#x") {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.strip_prefix('#')?.parse().ok()?,
            }),
        });
        match (c, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

pub fn attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        let i = rest.find(name)?;
        let before = rest[..i].chars().next_back().is_none_or(char::is_whitespace);
        let after = rest[i + name.len()..].trim_start();
        if let (true, Some(v)) = (before, after.strip_prefix('=')) {
            let v = v.trim_start();
            let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            return Some(entities(v[1..].split(q).next()?));
        }
        rest = &rest[i + name.len()..];
    }
}

type Parts = [(String, Vec<u8>)];

fn part<'a>(parts: &'a Parts, name: &str) -> std::borrow::Cow<'a, str> {
    parts.iter().find(|(n, _)| n == name).map_or("".into(), |(_, b)| String::from_utf8_lossy(b))
}

/// One level of table: text of the row now, does the row say it is a header, was one counted.
#[derive(Default)]
struct Table {
    text: bool,
    head: bool,
    counted: bool,
}

/// `parts` are the XML files of a Word file.
pub fn of_docx(parts: &Parts) -> Shape {
    let mut s = Shape::default();
    // Names of styles are English in every language; their ids are not.
    let (mut heads, mut id) = (Vec::<String>::new(), String::new());
    xml(&part(parts, "styles.xml"), |t| match t {
        Tok::Open("w:style", a, _) => id = attr(a, "w:styleId").unwrap_or_default(),
        Tok::Open("w:name", a, _) if attr(a, "w:val").is_some_and(|v| v.to_lowercase().starts_with("heading ")) => heads.push(std::mem::take(&mut id)),
        _ => {}
    });
    for (name, body) in parts.iter().filter(|(n, _)| n.starts_with("document") || n == "footnotes.xml" || n == "endnotes.xml") {
        let main = name.starts_with("document");
        let mut c = Counts::default();
        let (mut text, mut off, mut inside) = (String::new(), 0u32, false);
        // Of the paragraph now: heading, list item, has text.
        let mut p = (false, false, false);
        let mut tables: Vec<Table> = Vec::new();
        let gone = |n: &str| matches!(n, "w:del" | "w:moveFrom" | "mc:Fallback" | "w:instrText" | "w:delText");
        xml(&String::from_utf8_lossy(body), |t| match t {
            Tok::Open(n, _, closed) if gone(n) => {
                s.edits |= matches!(n, "w:del" | "w:moveFrom");
                off += !closed as u32;
            }
            Tok::Close(n) if gone(n) => off = off.saturating_sub(1),
            _ if off > 0 => {}
            Tok::Text(t) if inside => {
                if t.chars().any(char::is_alphanumeric) {
                    p.2 = true;
                    tables.iter_mut().for_each(|t| t.text = true);
                }
                text += &t;
            }
            Tok::Text(_) => {}
            Tok::Open("w:t", _, closed) => inside = !closed,
            Tok::Close("w:t") => inside = false,
            Tok::Open("w:tab" | "w:br" | "w:cr", ..) => text.push(' '),
            Tok::Open("w:p", ..) => {
                p = (false, false, false);
                text.push(' ');
            }
            Tok::Open("w:pStyle", a, _) => p.0 = attr(a, "w:val").is_some_and(|v| heads.contains(&v)),
            Tok::Open("w:numId", a, _) => p.1 = attr(a, "w:val").is_some_and(|v| v != "0"),
            Tok::Close("w:p") => {
                c.headings += (p.0 && p.2) as u32;
                c.items += (p.1 && !p.0 && p.2) as u32;
                p.2 = false;
                text.push(' ');
            }
            Tok::Open("w:tbl", ..) => {
                c.tables += 1;
                tables.push(Table::default());
            }
            Tok::Close("w:tbl") => drop(tables.pop()),
            Tok::Open("w:tr", ..) => tables.last_mut().into_iter().for_each(|t| (t.text, t.head) = (false, false)),
            Tok::Open("w:tblHeader", a, _) => tables.last_mut().into_iter().for_each(|t| t.head = !attr(a, "w:val").is_some_and(|v| matches!(v.as_str(), "0" | "false" | "off"))),
            Tok::Close("w:tr") => {
                if let Some(t) = tables.last_mut().filter(|t| t.head && t.text && !t.counted) {
                    t.counted = true;
                    c.table_heads += 1;
                }
            }
            Tok::Open("w:hyperlink", a, false) => c.links += attr(a, "r:id").is_some() as u32,
            Tok::Open("a:blip", a, _) => c.pictures += (attr(a, "r:embed").is_some() || attr(a, "r:link").is_some()) as u32,
            Tok::Open("c:chart" | "o:OLEObject" | "dgm:relIds", ..) => c.objects += 1,
            Tok::Open("w:footnoteReference" | "w:endnoteReference", ..) => c.notes += 1,
            Tok::Open("w:commentReference", ..) => c.comments += 1,
            _ => {}
        });
        words(&text, &mut s);
        if main {
            s.counts = c;
        }
    }
    s.counts.edges = parts.iter().any(|(n, b)| (n.starts_with("header") || n.starts_with("footer")) && has_letters(&String::from_utf8_lossy(b), "w:t")) as u32;
    s
}

/// Is there a letter in one of the `tag` elements?
fn has_letters(s: &str, tag: &str) -> bool {
    let (mut inside, mut yes) = (0u32, false);
    xml(s, |t| match t {
        Tok::Open(n, _, false) if n == tag => inside += 1,
        Tok::Close(n) if n == tag => inside = inside.saturating_sub(1),
        Tok::Text(t) if inside > 0 => yes |= t.chars().any(char::is_alphabetic),
        _ => {}
    });
    yes
}

/// `parts` are the XML files of a LibreOffice text document.
pub fn of_odt(parts: &Parts) -> Shape {
    let mut s = Shape::default();
    let edits = &mut s.edits;
    let c = &mut s.counts;
    let (mut text, mut off, mut body, mut p) = (String::new(), 0u32, false, 0u32);
    // Text since the start of the heading now, and of each open list item.
    let (mut head, mut items) = (false, Vec::<bool>::new());
    let mut tables: Vec<Table> = Vec::new();
    let gone = |n: &str| matches!(n, "text:tracked-changes" | "text:note-citation" | "office:forms" | "svg:title" | "svg:desc" | "text:table-of-content" | "text:sequence-decls" | "office:annotation");
    xml(&part(parts, "content.xml"), |t| match t {
        Tok::Open("office:text", ..) => body = true,
        _ if !body => {}
        Tok::Open(n, _, closed) if gone(n) => {
            c.comments += (n == "office:annotation" && off == 0) as u32;
            *edits |= n == "text:tracked-changes" && !closed;
            off += !closed as u32;
        }
        Tok::Close(n) if gone(n) => off = off.saturating_sub(1),
        _ if off > 0 => {}
        Tok::Text(t) if p > 0 => {
            if t.chars().any(char::is_alphanumeric) {
                head = true;
                items.iter_mut().for_each(|i| *i = true);
                tables.iter_mut().for_each(|t| t.text = true);
            }
            text += &t;
        }
        Tok::Open("text:p" | "text:h", _, false) => {
            p += 1;
            head = false;
            text.push(' ');
        }
        Tok::Close(n @ ("text:p" | "text:h")) => {
            p = p.saturating_sub(1);
            c.headings += (n == "text:h" && head) as u32;
            text.push(' ');
        }
        Tok::Open("text:s" | "text:tab" | "text:line-break", ..) => text.push(' '),
        Tok::Open("text:list-item", _, false) => items.push(false),
        Tok::Close("text:list-item") => c.items += items.pop().unwrap_or(false) as u32,
        Tok::Open("table:table", ..) => {
            c.tables += 1;
            tables.push(Table::default());
        }
        Tok::Close("table:table") => drop(tables.pop()),
        Tok::Open("table:table-header-rows", ..) => tables.last_mut().into_iter().for_each(|t| t.text = false),
        Tok::Close("table:table-header-rows") => c.table_heads += tables.last().is_some_and(|t| t.text) as u32,
        Tok::Open("text:a", a, false) => c.links += attr(a, "xlink:href").is_some_and(|h| !h.is_empty() && !h.starts_with('#')) as u32,
        Tok::Open("draw:object" | "draw:object-ole", ..) => c.objects += 1,
        Tok::Open("draw:image", a, _) => c.pictures += attr(a, "xlink:href").is_some_and(|h| !h.contains("ObjectReplacements")) as u32,
        Tok::Open("text:note", ..) => c.notes += 1,
        _ => {}
    });
    words(&text, &mut s);
    let style = part(parts, "styles.xml");
    s.counts.edges = ["style:header", "style:footer"].iter().any(|t| has_letters(&style, t)) as u32;
    s
}

/// `parts` are the XML files of an Excel file; the sheets are called `sheet1.xml` and so on.
pub fn of_xlsx(parts: &Parts) -> Shape {
    let mut s = Shape::default();
    let c = &mut s.counts;
    xml(&part(parts, "workbook.xml"), |t| c.sheets += matches!(t, Tok::Open("sheet", ..)) as u32);
    // A text that several cells hold is stored once, so count it for each cell.
    let list = |x: &str| {
        let (mut out, mut inside, mut sound) = (vec![String::new()], false, false);
        xml(x, |t| match t {
            Tok::Open("rPh", _, false) => sound = true,
            Tok::Close("rPh") => sound = false,
            Tok::Open("t", _, closed) => inside = !closed,
            Tok::Close("t") => inside = false,
            Tok::Close("si" | "is") | Tok::Open("si", _, true) => out.push(String::new()),
            Tok::Text(t) if inside && !sound => out.last_mut().into_iter().for_each(|o| *o += &t),
            _ => {}
        });
        out
    };
    let shared = list(&part(parts, "sharedStrings.xml"));
    let mut texts = String::new();
    for (_, b) in parts.iter().filter(|(n, _)| n.starts_with("sheet")) {
        let b = String::from_utf8_lossy(b);
        let (mut value, mut filled, mut points) = (false, false, false);
        xml(&b, |t| match t {
            Tok::Open("c", a, _) => (filled, points) = (false, attr(a, "t").as_deref() == Some("s")),
            Tok::Open("v" | "t", _, closed) => value = !closed,
            Tok::Close("v" | "t") => value = false,
            Tok::Text(t) if value => {
                filled |= !t.trim().is_empty();
                if let Some(s) = t.trim().parse::<usize>().ok().filter(|_| points).and_then(|n| shared.get(n)) {
                    texts += s;
                    texts.push(' ');
                }
            }
            Tok::Close("c") => c.cells += filled as u32,
            Tok::Open("f", ..) => c.formulas += 1,
            _ => {}
        });
        texts += &list(&b).join(" ");
    }
    c.objects = parts.iter().filter(|(n, _)| n.starts_with("chart") && n[5..].starts_with(|c: char| c.is_ascii_digit())).count() as u32;
    words(&texts, &mut s);
    s
}

/// `parts` are the XML files of a LibreOffice spreadsheet.
pub fn of_ods(parts: &Parts) -> Shape {
    let mut s = Shape::default();
    let c = &mut s.counts;
    // Numbers and dates count as cells; their text depends on the format.
    let (mut text, mut off, mut p, mut body, mut wordy) = (String::new(), 0u32, 0u32, false, false);
    // Equal cells and rows are stored once, with a number.
    let (mut rows, mut times, mut found) = (1u32, 1u32, HashMap::<String, u32>::new());
    xml(&part(parts, "content.xml"), |t| match t {
        Tok::Open("office:spreadsheet", ..) => body = true,
        _ if !body => {}
        Tok::Open("office:annotation" | "draw:frame", _, false) => off += 1,
        Tok::Close("office:annotation" | "draw:frame") => off = off.saturating_sub(1),
        Tok::Open("draw:object", ..) => c.objects += 1,
        _ if off > 0 => {}
        Tok::Open("table:table", ..) => c.sheets += 1,
        Tok::Open("table:table-cell", a, _) => {
            let n: u32 = attr(a, "table:number-columns-repeated").and_then(|n| n.parse().ok()).unwrap_or(1);
            let kind = attr(a, "office:value-type");
            wordy = kind.as_deref() == Some("string");
            times = n.saturating_mul(rows);
            c.cells += if kind.is_some() { times } else { 0 };
            c.formulas += if attr(a, "table:formula").is_some() { times } else { 0 };
        }
        Tok::Open("table:table-row", a, _) => rows = attr(a, "table:number-rows-repeated").and_then(|n| n.parse().ok()).unwrap_or(1),
        Tok::Close("table:table-cell") => *found.entry(std::mem::take(&mut text)).or_insert(0) += times,
        Tok::Open("text:p", _, false) => p += 1,
        Tok::Close("text:p") => {
            p = p.saturating_sub(1);
            text.push(' ');
        }
        Tok::Text(t) if p > 0 && wordy => text += &t,
        _ => {}
    });
    for (t, n) in found {
        let mut one = Shape::default();
        words(&t, &mut one);
        one.words.into_iter().for_each(|(w, k)| *s.words.entry(w).or_insert(0) += k * n);
        s.signs.extend(one.signs);
    }
    s
}

/// Marks the header rows of the tables in `content.xml` and turns them into plain rows. Pandoc
/// drops the header rows of LibreOffice files; `read.lua` makes the marked rows headers again. It
/// also drops the places that a merged cell covers, so that values move to a wrong column: they
/// become empty cells.
pub fn mark_heads(content: &str, mark: char) -> String {
    let content: &str = &content.replace("<table:covered-table-cell", "<table:table-cell").replace("</table:covered-table-cell", "</table:table-cell");
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(i) = rest.find("<table:table-header-rows") {
        let Some(e) = tag_end(&rest[i..]) else { break };
        out += &rest[..i];
        rest = &rest[i + e + 1..];
        // The first text of the row takes the mark, wherever that is.
        let end = rest.find("</table:table-header-rows>").unwrap_or(rest.len());
        let row = &rest[..end];
        let at = ["<text:p", "<text:h"].iter().filter_map(|t| row.find(t)).min();
        match at.and_then(|a| Some((a, a + tag_end(&row[a..])?))) {
            Some((_, e)) if !row[..e].ends_with('/') => out += &format!("{}{mark}{}", &row[..=e], &row[e + 1..]),
            Some((a, e)) => {
                let tag = &row[a + 1..a + 7];
                out += &format!("{}>{mark}</{tag}>{}", &row[..e - 1], &row[e + 1..]);
            }
            None => out += row,
        }
        rest = rest[end..].strip_prefix("</table:table-header-rows>").unwrap_or(&rest[end..]);
    }
    out + rest
}
