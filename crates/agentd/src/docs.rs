//! Changing one piece of a document in its place (D74): docx and odt by their own XML, Markdown by
//! its text. A person reads a paragraph as one text; in the file it is cut into pieces wherever the
//! look or a spelling mark changes. So each character here knows its place in the file.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::changes::row;
use crate::convert::{Changed, Converters, Doc};
use crate::edits::{Edited, No, cut};
use crate::sheets::{Parts, main_part, odf_esc, rels};
use crate::xml::{Edit, Tree, apply, chars, esc, put, swap, with_attr};

type R<T> = Result<T, No>;

pub enum What<'a> {
    Edit { find: &'a str, new: &'a str },
    Write { text: &'a str, after: Option<&'a str> },
    Set { find: &'a str, style: &'a str },
}

const PARAGRAPH: &str = "Use the exact text of one paragraph or one table cell, as files.read shows it.";
const RECORDED: &str = "This text is part of a recorded change that nobody accepted yet. Ask the user to accept or reject it first.";
const KEEPS: &str = "The document has recorded changes. They stay as they are, and this change is not recorded.";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Heading(u8),
    Item,
    /// Title, caption and so on: no model for a normal paragraph.
    Other,
}

/// Styles of special paragraphs, by their names in Word, LibreOffice and pandoc.
const NO_MODEL: [&str; 24] = [
    "Title", "Subtitle", "Author", "Date", "Abstract", "Caption", "Image Caption", "Table Caption", "Captioned Figure", "Figure", "FigureCaption", "FigureWithCaption", "Quote", "Intense Quote", "Quotations", "Block Text", "Signature", "Source Code", "Preformatted Text", "HTML Preformatted",
    "Footnote Text", "Endnote Text", "Table Contents", "Table Heading",
];

struct Piece {
    c: char,
    at: Range<usize>,
    /// The element that holds it, or that it is (a tab, a line break).
    el: usize,
    fixed: bool,
    /// In a recorded insertion.
    fresh: bool,
}

struct Para {
    el: usize,
    pieces: Vec<Piece>,
    kind: Kind,
    /// Recorded deletions, as places between the characters.
    holes: Vec<usize>,
}

impl Para {
    fn text(&self) -> String {
        self.pieces.iter().map(|p| p.c).collect()
    }
}

// ---------- finding a text ----------

/// White space as one space each; and the place of each character.
fn flat(t: impl Iterator<Item = char>, quotes: bool) -> (Vec<char>, Vec<usize>) {
    let (mut out, mut at) = (Vec::<char>::new(), Vec::new());
    for (i, c) in t.enumerate() {
        let c = match c {
            c if c.is_whitespace() => ' ',
            '\u{2018}' | '\u{2019}' if quotes => '\'',
            '\u{201c}' | '\u{201d}' if quotes => '"',
            c => c,
        };
        if c == ' ' && out.last() == Some(&' ') {
            continue;
        }
        out.push(c);
        at.push(i);
    }
    (out, at)
}

fn hits(text: &[char], find: &[char]) -> Vec<usize> {
    let (mut out, mut i) = (Vec::new(), 0);
    while !find.is_empty() && i + find.len() <= text.len() {
        if text[i..].starts_with(find) {
            out.push(i);
            i += find.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The marks of Markdown taken out: `files.read` shows documents with them.
fn unmarked(t: &str) -> String {
    let mut s = t.trim();
    let hashes = s.trim_start_matches('#');
    if hashes.len() < s.len() && hashes.starts_with(' ') {
        s = hashes.trim_start();
    }
    for m in ["- ", "* ", "+ ", "> "] {
        s = s.strip_prefix(m).unwrap_or(s);
    }
    let digits = s.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits.len() < s.len() && (digits.starts_with(". ") || digits.starts_with(") ")) {
        s = digits[2..].trim_start();
    }
    spans(s, false).0.into_iter().map(|s| s.text).collect()
}

/// Where a text is: number of the paragraph and its characters.
struct Hit {
    para: usize,
    from: usize,
    to: usize,
    /// Marks of Markdown or spaces at the edge had to be taken out to find it.
    bare: bool,
}

fn find(paras: &[Para], what: &str, arg: &str) -> R<Hit> {
    if what.trim().is_empty() {
        return Err(No::Arg(format!("{arg} is empty. {PARAGRAPH}")));
    }
    for (step, t) in [what.to_string(), what.trim().to_string(), unmarked(what)].into_iter().enumerate() {
        let want = flat(t.chars(), step > 0).0;
        let mut found = Vec::new();
        for (i, p) in paras.iter().enumerate() {
            let (text, at) = flat(p.pieces.iter().map(|p| p.c), step > 0);
            found.extend(hits(&text, &want).into_iter().map(|h| Hit { para: i, from: at[h], to: at.get(h + want.len()).copied().unwrap_or(p.pieces.len()), bare: step > 0 }));
        }
        match found.len() {
            0 => {}
            1 => return Ok(found.remove(0)),
            n => return Err(No::Many(format!("The text in {arg} is in the document {n} times. Use a longer piece of it that is there once."))),
        }
    }
    let more = if what.trim().contains("\n\n") || what.contains(" | ") { "It has more than one paragraph or table cell. " } else { "" };
    Err(No::Missing(format!("The text in {arg} is not in the main text of the document. {more}{PARAGRAPH}")))
}

// ---------- Markdown of the model ----------

#[derive(Debug, Clone, PartialEq, Default)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Para(Vec<Span>),
    Head(u8, Vec<Span>),
    Item { ordered: bool, level: usize, text: Vec<Span> },
    /// Rows of cells; the first is the header.
    Table(Vec<Vec<Vec<Span>>>),
}

/// Bold, italic and links of one paragraph. The flag: something else of Markdown is in it, which stays plain text.
/// `urls`: the address of a link stays, after its text.
fn spans(t: &str, urls: bool) -> (Vec<Span>, bool) {
    let c: Vec<char> = t.chars().collect();
    let (mut out, mut now, mut odd, mut i) = (Vec::<Span>::new(), Span::default(), false, 0);
    let closes = |from: usize, m: &str| {
        let m: Vec<char> = m.chars().collect();
        (from + 1..c.len()).any(|j| c[j..].starts_with(&m) && !c[j - 1].is_whitespace())
    };
    let opens = |j: usize| c.get(j).is_some_and(|x| !x.is_whitespace());
    let turn = |now: &mut Span, out: &mut Vec<Span>| {
        if !now.text.is_empty() {
            out.push(Span { text: std::mem::take(&mut now.text), ..now.clone() });
        }
    };
    while i < c.len() {
        let two = c[i] == '*' && c.get(i + 1) == Some(&'*');
        match c[i] {
            '\\' if c.get(i + 1).is_some_and(|x| x.is_ascii_punctuation()) => {
                now.text.push(c[i + 1]);
                i += 2;
            }
            '*' if two && (now.bold || (opens(i + 2) && closes(i + 2, "**"))) => {
                turn(&mut now, &mut out);
                now.bold = !now.bold;
                i += 2;
            }
            '*' if !two && (now.italic || (opens(i + 1) && closes(i + 1, "*"))) => {
                turn(&mut now, &mut out);
                now.italic = !now.italic;
                i += 1;
            }
            '`' if c[i + 1..].contains(&'`') || now.text.contains('`') => {
                odd = true;
                i += 1;
            }
            '[' => {
                let rest: String = c[i..].iter().collect();
                let link = rest.split_once("](").and_then(|(a, b)| Some((a[1..].to_string(), b.split_once(')')?.0.to_string()))).filter(|(a, u)| !a.contains(['[', '\n']) && !u.contains(char::is_whitespace));
                match link {
                    Some((a, u)) => {
                        now.text += &if a == u || !urls { a.clone() } else { format!("{a} ({u})") };
                        i += a.chars().count() + u.chars().count() + 4;
                        odd = true;
                    }
                    None => {
                        now.text.push('[');
                        i += 1;
                    }
                }
            }
            x => {
                now.text.push(x);
                i += 1;
            }
        }
    }
    turn(&mut now, &mut out);
    (out, odd)
}

fn item(l: &str) -> Option<(bool, usize, &str)> {
    let t = l.trim_start();
    let level = l[..l.len() - t.len()].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>().div_ceil(3).min(2);
    for m in ["- ", "* ", "+ ", "• "] {
        if let Some(r) = t.strip_prefix(m) {
            return Some((false, level, r.trim()));
        }
    }
    let d = t.trim_start_matches(|c: char| c.is_ascii_digit());
    let short = (1..=3).contains(&(t.len() - d.len()));
    d.strip_prefix(". ").or(d.strip_prefix(") ")).filter(|_| short).map(|r| (true, level, r.trim()))
}

fn blocks(text: &str) -> (Vec<Block>, bool) {
    let (mut out, mut odd, mut open) = (Vec::<Block>::new(), false, String::new());
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    let read = |t: &str, odd: &mut bool| {
        let (s, o) = spans(t, true);
        *odd |= o;
        s
    };
    fn close(open: &mut String, out: &mut Vec<Block>, odd: &mut bool) {
        if !open.trim().is_empty() {
            let (s, o) = spans(open.trim_end(), true);
            *odd |= o;
            out.push(Block::Para(s));
        }
        open.clear();
    }
    let cells = |l: &str| l.trim().trim_start_matches('|').trim_end_matches('|').split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>();
    while i < lines.len() {
        let l = lines[i];
        let t = l.trim();
        let n = t.len() - t.trim_start_matches('#').len();
        let rule = |l: &str| l.contains('-') && l.contains('|') && l.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '));
        if t.is_empty() {
            close(&mut open, &mut out, &mut odd);
        } else if (1..=6).contains(&n) && t[n..].starts_with(' ') {
            close(&mut open, &mut out, &mut odd);
            out.push(Block::Head(n.min(3) as u8, read(t[n..].trim().trim_end_matches('#').trim_end(), &mut odd)));
        } else if t.contains('|') && lines.get(i + 1).is_some_and(|l| rule(l.trim())) {
            close(&mut open, &mut out, &mut odd);
            let mut rows = vec![cells(t)];
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            let wide = rows.iter().map(Vec::len).max().unwrap_or(1);
            rows.iter_mut().for_each(|r| r.resize(wide, String::new()));
            out.push(Block::Table(rows.into_iter().map(|r| r.iter().map(|c| read(c, &mut odd)).collect()).collect()));
            continue;
        } else if let Some((ordered, level, r)) = item(l) {
            close(&mut open, &mut out, &mut odd);
            out.push(Block::Item { ordered, level, text: read(r, &mut odd) });
        } else {
            odd |= t.starts_with("```") || t.starts_with("> ") || t.starts_with("![") || t.starts_with("---");
            if !open.is_empty() {
                open.push('\n');
            }
            open += t;
        }
        i += 1;
    }
    close(&mut open, &mut out, &mut odd);
    (out, odd)
}

// ---------- the parts that change ----------

struct Work<'a> {
    old: &'a Parts,
    new: BTreeMap<String, String>,
}

impl Work<'_> {
    fn get(&self, n: &str) -> Option<&str> {
        self.new.get(n).or_else(|| self.old.get(n)).map(String::as_str)
    }
    fn edit(&mut self, n: &str, e: Vec<Edit>) -> R<()> {
        let t = apply(self.get(n).ok_or("a part is missing")?, e)?;
        self.new.insert(n.to_string(), t);
        Ok(())
    }
}

const RPR: [&str; 40] = [
    "w:rStyle", "w:rFonts", "w:b", "w:bCs", "w:i", "w:iCs", "w:caps", "w:smallCaps", "w:strike", "w:dstrike", "w:outline", "w:shadow", "w:emboss", "w:imprint", "w:noProof", "w:snapToGrid", "w:vanish", "w:webHidden", "w:color", "w:spacing", "w:w", "w:kern",
    "w:position", "w:sz", "w:szCs", "w:highlight", "w:u", "w:effect", "w:bdr", "w:shd", "w:fitText", "w:vertAlign", "w:rtl", "w:cs", "w:em", "w:lang", "w:eastAsianLayout", "w:specVanish", "w:oMath", "w:rPrChange",
];
const PPR: [&str; 36] = [
    "w:pStyle", "w:keepNext", "w:keepLines", "w:pageBreakBefore", "w:framePr", "w:widowControl", "w:numPr", "w:suppressLineNumbers", "w:pBdr", "w:shd", "w:tabs", "w:suppressAutoHyphens", "w:kinsoku", "w:wordWrap", "w:overflowPunct", "w:topLinePunct", "w:autoSpaceDE",
    "w:autoSpaceDN", "w:bidi", "w:adjustRightInd", "w:snapToGrid", "w:spacing", "w:ind", "w:contextualSpacing", "w:mirrorIndents", "w:suppressOverlap", "w:jc", "w:textDirection", "w:textAlignment", "w:textboxTightWrap", "w:outlineLvl", "w:divId", "w:cnfStyle", "w:rPr", "w:sectPr", "w:pPrChange",
];

/// Properties of a run or paragraph again: some taken out, some put in, in the order that Word asks for.
fn props(old: &str, name: &str, order: &[&str], out: &[&str], new: &[(&str, String)]) -> R<String> {
    let mut kids: Vec<(usize, String)> = Vec::new();
    let mut open = format!("<{name}>");
    if !old.is_empty() {
        let t = Tree::new(old)?;
        open = t.tag(0).trim_end_matches(['/', '>']).to_string() + ">";
        for k in t.kids(0) {
            let n = t.name(k);
            if !out.contains(&n) && !new.iter().any(|x| x.0 == n) {
                // What is not in the list belongs before the record of an older look.
                let place = order.iter().position(|o| *o == n).map_or(order.len() * 2 - 3, |i| i * 2);
                kids.push((place, t.text(k).to_string()));
            }
        }
    }
    kids.extend(new.iter().map(|(n, x)| (order.iter().position(|o| o == n).unwrap_or(0) * 2, x.clone())));
    kids.sort_by_key(|k| k.0);
    Ok(if kids.is_empty() { String::new() } else { format!("{open}{}</{name}>", kids.into_iter().map(|k| k.1).collect::<String>()) })
}

/// What marks some words and not a whole text. New text gets it only from its own Markdown.
const MARKS: [&str; 12] = ["w:b", "w:bCs", "w:i", "w:iCs", "w:u", "w:caps", "w:smallCaps", "w:strike", "w:dstrike", "w:highlight", "w:shd", "w:vertAlign"];

fn look(bold: bool, italic: bool, underline: bool) -> Vec<(&'static str, String)> {
    let mut v: Vec<(&str, String)> = Vec::new();
    if bold {
        v.extend([("w:b", "<w:b/>".into()), ("w:bCs", "<w:bCs/>".into())]);
    }
    if italic {
        v.extend([("w:i", "<w:i/>".into()), ("w:iCs", "<w:iCs/>".into())]);
    }
    if underline {
        v.push(("w:u", "<w:u w:val=\"single\"/>".into()));
    }
    v
}

/// Text inside a `w:t`, with line breaks and tabs as elements of their own.
fn word_text(t: &str) -> String {
    esc(&t.replace('\r', "")).replace('\n', "</w:t><w:br/><w:t xml:space=\"preserve\">").replace('\t', "</w:t><w:tab/><w:t xml:space=\"preserve\">")
}

fn word_run(rpr: &str, t: &str) -> String {
    format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r>", word_text(t)).replace("<w:t xml:space=\"preserve\"></w:t>", "")
}

// ---------- Word: reading ----------

struct Style {
    id: String,
    name: String,
    based: Option<String>,
    num: bool,
}

struct Word<'a> {
    t: Tree<'a>,
    styles: Vec<Style>,
    paras: Vec<Para>,
}

fn word_styles(s: Option<&str>) -> R<Vec<Style>> {
    let Some(s) = s else { return Ok(vec![]) };
    let t = Tree::new(s)?;
    Ok(t.kids(0)
        .filter(|k| t.name(*k) == "w:style" && t.attr(*k, "w:type").as_deref() == Some("paragraph"))
        .map(|k| Style {
            id: t.attr(k, "w:styleId").unwrap_or_default(),
            name: t.kid(k, "w:name").and_then(|n| t.attr(n, "w:val")).unwrap_or_default().to_lowercase(),
            based: t.kid(k, "w:basedOn").and_then(|n| t.attr(n, "w:val")),
            num: t.kid(k, "w:pPr").and_then(|p| t.kid(p, "w:numPr")).is_some(),
        })
        .collect())
}

impl<'a> Word<'a> {
    fn new(s: &'a str, styles: Option<&str>) -> R<Word<'a>> {
        let mut w = Word { t: Tree::new(s)?, styles: word_styles(styles)?, paras: vec![] };
        let t = &w.t;
        let body = t.kid(0, "w:body").ok_or("it has no text")?;
        let (mut paras, mut i) = (Vec::new(), body + 1);
        while i < t.all(body).end {
            // The same thing again for old programs, and what was deleted.
            if matches!(t.name(i), "mc:Fallback" | "w:del" | "w:moveFrom") && !t.name(t.els[i].up).ends_with("rPr") {
                i = t.all(i).end;
                continue;
            }
            if t.name(i) == "w:p" {
                let mut p = Para { el: i, pieces: vec![], kind: Kind::Plain, holes: vec![] };
                word_pieces(t, i, false, &mut p)?;
                let (kind, skip) = w.kind(i);
                p.kind = kind;
                if !skip {
                    paras.push(p);
                }
            }
            i += 1;
        }
        w.paras = paras;
        Ok(w)
    }

    fn style(&self, id: &str) -> Option<&Style> {
        self.styles.iter().find(|s| s.id == id)
    }

    /// What the paragraph is, and whether it is a line of the table of contents.
    fn kind(&self, p: usize) -> (Kind, bool) {
        let t = &self.t;
        let ppr = t.kid(p, "w:pPr");
        let val = |n: &str| ppr.and_then(|x| t.kid(x, n)).and_then(|k| t.attr(k, "w:val"));
        let num = ppr.and_then(|x| t.kid(x, "w:numPr")).and_then(|n| t.kid(n, "w:numId")).and_then(|n| t.attr(n, "w:val"));
        let mut style = val("w:pStyle").and_then(|id| self.style(&id));
        let own = style.map_or("", |s| s.name.as_str());
        let toc = own.starts_with("toc ") || own.starts_with("table of figures");
        let (mut from_style, mut n) = (false, 0);
        let mut head = None;
        while let Some(s) = style {
            head = head.or(s.name.strip_prefix("heading ").and_then(|n| n.trim().parse().ok()));
            from_style |= s.num;
            n += 1;
            style = s.based.as_deref().filter(|_| n < 12).and_then(|b| self.style(b));
        }
        let kind = match (head, num.as_deref()) {
            (Some(n), _) => Kind::Heading(n),
            (None, Some(n)) if n != "0" => Kind::Item,
            (None, None) if from_style => Kind::Item,
            _ if NO_MODEL.iter().any(|n| own == n.to_lowercase()) => Kind::Other,
            _ => Kind::Plain,
        };
        (kind, toc)
    }

    fn ppr(&self, p: usize) -> &'a str {
        self.t.kid(p, "w:pPr").map_or("", |k| self.t.text(k))
    }
    fn rpr(&self, r: usize) -> &'a str {
        self.t.kid(r, "w:rPr").map_or("", |k| self.t.text(k))
    }
    /// The run that holds a character.
    fn run(&self, p: &Piece) -> usize {
        self.t.around(p.el).find(|i| self.t.name(*i) == "w:r").unwrap_or(p.el)
    }

    /// The look of a normal paragraph near number `i`: its properties and those of its main run.
    fn model(&self, i: Option<usize>) -> R<(String, String)> {
        let body = self.t.kid(0, "w:body").unwrap_or(0);
        let up = i.map_or(body, |i| self.t.els[self.paras[i].el].up);
        let good = |j: &usize| {
            let p = &self.paras[*j];
            p.kind == Kind::Plain && p.pieces.iter().any(|c| c.c.is_alphanumeric()) && self.t.els[p.el].up == up
        };
        let n = self.paras.len();
        let near = match i {
            Some(i) => (i..n).find(good).filter(|j| *j <= i + 3).or_else(|| (0..i).rev().find(good)).or_else(|| (i..n).find(good)),
            None => (0..n).rev().find(good),
        };
        let Some(j) = near else { return Ok(Default::default()) };
        let ppr = props(self.ppr(self.paras[j].el), "w:pPr", &PPR, &["w:numPr", "w:sectPr", "w:pPrChange", "w:pageBreakBefore", "w:framePr", "w:keepNext", "w:rPr", "w:cnfStyle"], &[])?;
        Ok((ppr, self.font(&self.paras[j], Some(j) == i)?))
    }

    /// Font and size of most of a paragraph, and its colour for text right beside it.
    fn font(&self, p: &Para, beside: bool) -> R<String> {
        let mut size: BTreeMap<usize, usize> = BTreeMap::new();
        for c in p.pieces.iter().filter(|c| !self.t.around(c.el).any(|e| self.t.name(e) == "w:hyperlink")) {
            *size.entry(self.run(c)).or_default() += 1;
        }
        let Some((r, _)) = size.into_iter().max_by_key(|x| x.1) else { return Ok(String::new()) };
        let mut out = vec!["w:rPrChange", "w:rStyle", "w:vanish", "w:lang"];
        out.extend(MARKS);
        if !beside {
            out.push("w:color");
        }
        props(self.rpr(r), "w:rPr", &RPR, &out, &[])
    }
}

fn word_pieces(t: &Tree, el: usize, fresh: bool, p: &mut Para) -> R<()> {
    for k in t.kids(el) {
        let fixed = |c: char| Piece { c, at: t.els[k].start..t.els[k].end, el: k, fixed: true, fresh };
        match t.name(k) {
            "w:t" => {
                let c = chars(t.s, t.els[k].open..t.els[k].close).ok_or("its text has something else inside")?;
                p.pieces.extend(c.into_iter().map(|(c, at)| Piece { c, at, el: k, fixed: false, fresh }));
            }
            "w:tab" | "w:ptab" => p.pieces.push(fixed('\t')),
            "w:br" | "w:cr" => p.pieces.push(fixed('\n')),
            "w:noBreakHyphen" => p.pieces.push(fixed('-')),
            "w:del" | "w:moveFrom" => p.holes.push(p.pieces.len()),
            // Text boxes hold paragraphs of their own.
            "w:p" | "w:pPr" | "w:rPr" | "mc:Fallback" | "w:drawing" | "w:pict" | "w:object" | "w:instrText" | "w:sdtPr" => {}
            n => word_pieces(t, k, fresh || matches!(n, "w:ins" | "w:moveTo"), p)?,
        }
    }
    Ok(())
}

// ---------- LibreOffice: reading ----------

struct Odt<'a> {
    t: Tree<'a>,
    paras: Vec<Para>,
    /// Name of a style and the one it is made from, from both parts.
    base: BTreeMap<String, String>,
}

impl<'a> Odt<'a> {
    fn new(s: &'a str, styles: &str) -> R<Odt<'a>> {
        let t = Tree::new(s)?;
        let st = Tree::new(styles)?;
        let mut base = BTreeMap::new();
        for t in [&st, &t] {
            for k in (0..t.els.len()).filter(|k| t.name(*k) == "style:style" && t.attr(*k, "style:family").as_deref() == Some("paragraph")) {
                if let (Some(n), Some(p)) = (t.attr(k, "style:name"), t.attr(k, "style:parent-style-name")) {
                    base.insert(n, p);
                }
            }
        }
        let body = t.first("office:text").ok_or("it has no text")?;
        let (mut paras, mut i, mut open) = (Vec::new(), body + 1, 0u32);
        while i < t.all(body).end {
            let n = t.name(i);
            if matches!(n, "text:tracked-changes" | "office:annotation" | "text:note" | "text:table-of-content" | "office:forms") || n.ends_with("-index") {
                i = t.all(i).end;
                continue;
            }
            if n == "text:change-start" && !matches!(t.name(t.els[i].up), "text:p" | "text:h" | "text:span" | "text:a") {
                open += 1;
            }
            if n == "text:change-end" && !matches!(t.name(t.els[i].up), "text:p" | "text:h" | "text:span" | "text:a") {
                open = open.saturating_sub(1);
            }
            if matches!(n, "text:p" | "text:h") {
                let mut p = Para { el: i, pieces: vec![], kind: Kind::Plain, holes: vec![] };
                odt_pieces(&t, i, &mut open, &mut p)?;
                p.kind = if n == "text:h" {
                    Kind::Heading(t.attr(i, "text:outline-level").and_then(|l| l.parse().ok()).unwrap_or(1))
                } else if t.around(i).skip(1).take_while(|k| !matches!(t.name(*k), "table:table-cell" | "draw:text-box")).any(|k| t.name(k) == "text:list-item") {
                    Kind::Item
                } else {
                    let mut s = t.attr(i, "text:style-name").unwrap_or_default();
                    let mut other = false;
                    for _ in 0..12 {
                        other |= NO_MODEL.contains(&s.replace("_20_", " ").as_str());
                        match base.get(&s) {
                            Some(p) => s = p.clone(),
                            None => break,
                        }
                    }
                    if other { Kind::Other } else { Kind::Plain }
                };
                paras.push(p);
            }
            i += 1;
        }
        Ok(Odt { t, paras, base })
    }

    /// Properties of a style that this document made for itself.
    fn auto(&self, name: &str) -> Option<usize> {
        let a = self.t.kid(0, "office:automatic-styles")?;
        self.t.kids(a).find(|k| self.t.attr(*k, "style:name").as_deref() == Some(name))
    }

    /// Does the style start a new page?
    fn breaks(&self, name: &str) -> bool {
        self.auto(name).is_some_and(|k| self.t.text(k).contains("master-page-name=\"") || self.t.text(k).contains("fo:break-"))
    }

    fn model(&self, i: Option<usize>) -> (String, Option<String>) {
        let body = self.t.first("office:text").unwrap_or(0);
        // A list has no plain paragraphs of its own.
        let home = |p: usize| self.t.around(p).skip(1).find(|k| !matches!(self.t.name(*k), "text:list" | "text:list-item" | "text:section")).unwrap_or(body);
        let up = i.map_or(body, |i| home(self.paras[i].el));
        let good = |j: &usize| {
            let p = &self.paras[*j];
            p.kind == Kind::Plain && p.pieces.iter().any(|c| c.c.is_alphanumeric()) && home(p.el) == up
        };
        let n = self.paras.len();
        let near = match i {
            Some(i) => (i..n).find(good).filter(|j| *j <= i + 3).or_else(|| (0..i).rev().find(good)).or_else(|| (i..n).find(good)),
            None => (0..n).rev().find(good),
        };
        near.map_or(("Standard".into(), None), |j| self.own_look(&self.paras[j]))
    }

    /// The style of a paragraph and of most of its text.
    fn own_look(&self, p: &Para) -> (String, Option<String>) {
        let mut s = self.t.attr(p.el, "text:style-name").unwrap_or("Standard".into());
        if self.breaks(&s) {
            s = self.base.get(&s).cloned().unwrap_or("Standard".into());
        }
        let mut size: BTreeMap<Option<String>, usize> = BTreeMap::new();
        for c in &p.pieces {
            let e = if c.fixed { self.t.els[c.el].up } else { c.el };
            *size.entry(Some(e).filter(|e| self.t.name(*e) == "text:span").and_then(|e| self.t.attr(e, "text:style-name"))).or_default() += 1;
        }
        (s, size.into_iter().max_by_key(|x| x.1).and_then(|x| x.0))
    }
}

fn odt_pieces(t: &Tree, el: usize, open: &mut u32, p: &mut Para) -> R<()> {
    let mut from = t.els[el].open;
    let text = |r: Range<usize>, open: u32, p: &mut Para| -> R<()> {
        let c = chars(t.s, r).ok_or("its text has something else inside")?;
        p.pieces.extend(c.into_iter().map(|(c, at)| Piece { c, at, el, fixed: false, fresh: open > 0 }));
        Ok(())
    };
    for k in t.kids(el) {
        text(from..t.els[k].start, *open, p)?;
        from = t.els[k].end;
        let fixed = |c: char| Piece { c, at: t.els[k].start..t.els[k].end, el: k, fixed: true, fresh: *open > 0 };
        match t.name(k) {
            "text:s" => {
                let n = t.attr(k, "text:c").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).min(1000);
                p.pieces.extend((0..n).map(|_| fixed(' ')));
            }
            "text:tab" => p.pieces.push(fixed('\t')),
            "text:line-break" => p.pieces.push(fixed('\n')),
            "text:change" => p.holes.push(p.pieces.len()),
            "text:change-start" => *open += 1,
            "text:change-end" => *open = open.saturating_sub(1),
            "text:note" | "office:annotation" | "office:annotation-end" | "draw:frame" | "draw:custom-shape" | "draw:g" | "text:p" | "text:ruby-text" => {}
            _ => odt_pieces(t, k, open, p)?,
        }
    }
    text(from..t.els[el].close, *open, p)
}

// ---------- both ----------

/// Takes the found characters out and puts the new text at the first of them.
fn replace(p: &Para, h: &Hit, new: &str) -> R<Vec<Edit>> {
    let found = &p.pieces[h.from..h.to];
    let first = found.iter().find(|c| !c.fixed).ok_or(No::Arg("find holds only white space. Use a longer piece of text.".into()))?;
    let mut e = vec![put(first.at.start, new)];
    let mut last = 0;
    for c in found {
        // Several spaces can be one element.
        if c.at.start >= last {
            e.push(swap(c.at.clone(), ""));
            last = c.at.end;
        }
    }
    Ok(e)
}

/// Text in a recorded change belongs to somebody's open question.
fn settled(p: &Para, h: &Hit) -> R<()> {
    if p.pieces[h.from..h.to].iter().any(|c| c.fresh) || p.holes.iter().any(|x| *x > h.from && *x < h.to) {
        return Err(No::Conflict(RECORDED.into()));
    }
    Ok(())
}

fn style_name(style: &str) -> R<&'static str> {
    Ok(match style {
        "bold" => "bold",
        "italic" => "italic",
        "underline" => "underline",
        "heading1" => "a heading of level 1",
        "heading2" => "a heading of level 2",
        "heading3" => "a heading of level 3",
        "bullet" => "a point of a list",
        "normal" => "normal text",
        _ => return Err(No::Arg("style must be one of: bold, italic, underline, heading1, heading2, heading3, bullet, normal.".into())),
    })
}

fn level(style: &str) -> Option<u8> {
    style.strip_prefix("heading")?.parse().ok()
}

/// What the question says about an edit.
fn said(what: &What, para: Option<&str>, found: &str, odd: bool, edits: bool) -> R<Edited> {
    let mut rows = Vec::new();
    let (title, texts, did);
    match what {
        What::Edit { new, .. } => {
            title = "Change text in a document";
            rows.extend(para.map(|p| row("Paragraph now", cut(p, 300))));
            texts = vec![row("Old text", found), row("New text", if new.is_empty() { "(nothing: the old text goes)" } else { new })];
            did = "replaced 1 match".to_string();
        }
        What::Write { text, .. } => {
            title = "Add text to a document";
            rows.push(row("Where", para.map_or("at the end".to_string(), |p| format!("after the paragraph: {}", cut(p, 300)))));
            texts = vec![row("Text to add", *text)];
            did = format!("added text {}", if para.is_some() { "after the given paragraph" } else { "at the end" });
        }
        What::Set { style, .. } => {
            title = "Change the look of text in a document";
            let whole = !matches!(*style, "bold" | "italic" | "underline");
            rows.push(row("New look", style_name(style)?));
            texts = vec![row(if whole { "The whole paragraph" } else { "Only this text" }, if whole { para.unwrap_or(found) } else { found })];
            did = format!("made {:?} {}", cut(if whole { para.unwrap_or(found) } else { found }, 60), style_name(style)?);
        }
    }
    let mut note = None;
    if odd {
        let w = "Links, code, quotes and pictures of Markdown are added as plain text.";
        rows.push(row("Take care", w));
        note = Some(format!("Tell the user: {w}"));
    }
    if edits {
        rows.push(row("Recorded changes", KEEPS));
        note = Some(format!("{}Tell the user: {KEEPS}", note.map(|n| n + " ").unwrap_or_default()));
    }
    Ok(Edited { data: vec![], title, rows, texts, did, note })
}

fn same_look() -> No {
    No::Arg("The text already looks like that. Nothing was changed.".into())
}

/// The new parts of a docx or odt file.
pub fn office(doc: Doc, parts: &Parts, what: &What) -> R<(Changed, Edited)> {
    if let What::Write { text, .. } = what
        && text.trim().is_empty()
    {
        return Err(No::Arg("text is empty.".into()));
    }
    if let What::Set { style, .. } = what {
        style_name(style)?;
    }
    let (new, e) = if doc == Doc::Docx { word(parts, what)? } else { odt(parts, what)? };
    Ok((new.into_iter().filter(|(n, t)| parts.get(n) != Some(t)).collect(), e))
}

// ---------- Word: changing ----------

fn word(parts: &Parts, what: &What) -> R<(BTreeMap<String, String>, Edited)> {
    let main = main_part(parts)?;
    let rel = rels(parts, &main);
    let part = |kind: &str| rel.values().find(|r| r.0 == kind).map(|r| r.1.clone()).filter(|p| parts.contains_key(p));
    let settings = part("settings").and_then(|p| parts.get(&p)).map(|s| Tree::new(s)).transpose()?;
    let set = |n: &str| settings.as_ref().and_then(|t| Some((t, t.kid(0, n)?)));
    let on = |v: Option<String>| !matches!(v.as_deref(), Some("0" | "false" | "off"));
    if set("w:documentProtection").is_some_and(|(t, k)| t.attr(k, "w:enforcement").is_some() && on(t.attr(k, "w:enforcement"))) {
        return Err(No::Conflict("The document is protected against changes. Ask the user to take the protection off first.".into()));
    }
    let styles = part("styles");
    let w = Word::new(&parts[&main], styles.as_ref().map(|s| parts[s].as_str()))?;
    let edits = set("w:trackRevisions").is_some_and(|(t, k)| on(t.attr(k, "w:val"))) || w.t.els.iter().enumerate().any(|(i, _)| matches!(w.t.name(i), "w:ins" | "w:del" | "w:moveTo" | "w:moveFrom" | "w:rPrChange" | "w:pPrChange"));
    let mut work = Work { old: parts, new: BTreeMap::new() };
    let e = match what {
        What::Edit { find: f, new } => {
            let h = find(&w.paras, f, "find")?;
            let p = &w.paras[h.para];
            settled(p, &h)?;
            bound(&w.t, p, &h)?;
            let new = if h.bare { unmarked(new) } else { new.to_string() };
            let found: String = p.text().chars().skip(h.from).take(h.to - h.from).collect();
            if new == found {
                return Err(No::Arg("The new text is the same as the old one. Nothing was changed.".into()));
            }
            let mut e = replace(p, &h, &word_text(&new))?;
            keep_spaces(&w.t, &p.pieces[h.from..h.to], &mut e);
            work.edit(&main, e)?;
            said(&What::Edit { find: f, new: &new }, Some(&p.text()), &found, false, edits)?
        }
        What::Set { find: f, style } => {
            let h = find(&w.paras, f, "find")?;
            let p = &w.paras[h.para];
            settled(p, &h)?;
            let e = match level(style) {
                _ if matches!(*style, "bold" | "italic" | "underline") => word_look(&w, p, &h, &look(*style == "bold", *style == "italic", *style == "underline"))?,
                n => word_kind(&w, h.para, n, *style == "bullet", &mut work, &main, styles.as_deref())?,
            };
            work.edit(&main, e)?;
            let found: String = p.text().chars().skip(h.from).take(h.to - h.from).collect();
            said(what, Some(&p.text()), &found, false, edits)?
        }
        What::Write { text, after } => {
            let h = after.map(|a| find(&w.paras, a, "after")).transpose()?.map(|h| h.para);
            let (b, odd) = blocks(text);
            let body = w.t.kid(0, "w:body").unwrap_or(0);
            let end = w.t.kids(body).last().filter(|k| w.t.name(*k) == "w:sectPr").map_or(w.t.els[body].close, |k| w.t.els[k].start);
            let at = h.map_or(end, |i| w.t.els[w.paras[i].el].end);
            let xml = word_blocks(&w, &b, h, at, &mut work, &main, styles.as_deref())?;
            work.edit(&main, vec![put(at, xml)])?;
            let p = h.map(|i| w.paras[i].text());
            said(what, p.as_deref(), "", odd, edits)?
        }
    };
    Ok((work.new, e))
}

/// Word fills some fields again from the properties of the document, over any change.
fn bound(t: &Tree, p: &Para, h: &Hit) -> R<()> {
    let hit = p.pieces[h.from..h.to].iter().any(|c| t.around(c.el).any(|k| t.name(k) == "w:sdt" && t.kid(k, "w:sdtPr").is_some_and(|s| t.kid(s, "w:dataBinding").is_some())));
    if hit { Err(No::Conflict("This text is a field that the document fills from its properties. It must be changed there. Tell the user.".into())) } else { Ok(()) }
}

/// Without this mark Word drops spaces at the edge of a piece.
fn keep_spaces(t: &Tree, found: &[Piece], e: &mut Vec<Edit>) {
    let mut els: Vec<usize> = found.iter().filter(|c| !c.fixed).map(|c| c.el).collect();
    els.dedup();
    for k in els.into_iter().filter(|k| t.attr(*k, "xml:space").is_none()) {
        e.push(swap(t.els[k].start..t.els[k].open, with_attr(t.tag(k), "xml:space", Some("preserve"))));
    }
}

/// Bold, italic or underline for some characters. A run that is only partly meant is cut.
fn word_look(w: &Word, p: &Para, h: &Hit, look: &[(&str, String)]) -> R<Vec<Edit>> {
    let t = &w.t;
    let mut e = Vec::new();
    let mut same = true;
    let mut runs: Vec<usize> = p.pieces[h.from..h.to].iter().map(|c| w.run(c)).collect();
    runs.dedup();
    for r in runs {
        if t.name(r) != "w:r" {
            return Err("this text cannot get another look".into());
        }
        let own: Vec<usize> = (0..p.pieces.len()).filter(|i| w.run(&p.pieces[*i]) == r).collect();
        let (first, last) = (own[0], own[own.len() - 1]);
        let (from, to) = (h.from.max(first), h.to.min(last + 1));
        let old = w.rpr(r);
        let new = props(old, "w:rPr", &RPR, &[], look)?;
        same &= new == old;
        let mut mark = |i: usize, rpr: &str| {
            let c = &p.pieces[i];
            let start = i == 0 || p.pieces[i - 1].el != c.el;
            let head = format!("{}{rpr}", t.tag(r));
            if c.fixed || start {
                e.push(put(t.els[c.el].start, format!("</w:r>{head}")));
            } else {
                e.push(put(c.at.start, format!("</w:t></w:r>{head}<w:t xml:space=\"preserve\">")));
                if t.attr(c.el, "xml:space").is_none() {
                    e.push(swap(t.els[c.el].start..t.els[c.el].open, with_attr(t.tag(c.el), "xml:space", Some("preserve"))));
                }
            }
        };
        if from > first {
            mark(from, &new);
        }
        if to <= last {
            mark(to, old);
        }
        if from == first {
            e.push(match t.kid(r, "w:rPr") {
                Some(k) => swap(t.els[k].start..t.els[k].end, new),
                None => put(t.els[r].open, new),
            });
        }
    }
    if same {
        return Err(same_look());
    }
    // Both cuts can be in one piece.
    let mut seen = Vec::new();
    e.retain(|x| x.at.is_empty() || !seen.contains(&x.at.start) && { seen.push(x.at.start); true });
    Ok(e)
}

/// The id of the real heading style; it is added when the file has none.
fn word_heading(w: &Word, n: u8, work: &mut Work, styles: Option<&str>) -> R<String> {
    let name = format!("heading {n}");
    if let Some(s) = w.styles.iter().find(|s| s.name == name) {
        return Ok(s.id.clone());
    }
    let part = styles.ok_or("it has no styles")?;
    let text = work.get(part).ok_or("it has no styles")?.to_string();
    let t = Tree::new(&text)?;
    let ids: Vec<String> = t.kids(0).filter_map(|k| t.attr(k, "w:styleId")).collect();
    let id = [String::new(), "A".into(), "B".into()].into_iter().map(|x| format!("Heading{n}{x}")).find(|i| !ids.contains(i)).ok_or("a heading style has no free name")?;
    if text.contains(&format!("<w:name w:val=\"{name}\"/>")) {
        return Ok(id);
    }
    let base = t.kids(0).find(|k| t.name(*k) == "w:style" && t.attr(*k, "w:type").as_deref() == Some("paragraph") && t.attr(*k, "w:default").as_deref() == Some("1")).and_then(|k| t.attr(k, "w:styleId"));
    let base = base.map(|b| format!("<w:basedOn w:val=\"{0}\"/><w:next w:val=\"{0}\"/>", esc(&b))).unwrap_or_default();
    let (size, before) = [(32, 360), (26, 240), (24, 200)][n as usize - 1];
    let new = format!("<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/>{base}<w:uiPriority w:val=\"9\"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before=\"{before}\" w:after=\"80\"/><w:outlineLvl w:val=\"{}\"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr></w:style>", n - 1);
    let at = t.els[0].close;
    work.edit(part, vec![put(at, new)])?;
    Ok(id)
}

/// A list for points or numbers: the number that paragraphs name. `fresh` = a list that starts at 1.
fn word_list(work: &mut Work, main: &str, ordered: bool, fresh: bool) -> R<String> {
    let now: Parts = work.old.iter().chain(&work.new).map(|(a, b)| (a.clone(), b.clone())).collect();
    let part = rels(&now, main).into_values().find(|r| r.0 == "numbering").map(|r| r.1).filter(|p| now.contains_key(p));
    let part = match part {
        Some(p) => p,
        None => {
            let (folder, name) = main.rsplit_once('/').unwrap_or(("", main));
            let p = format!("{folder}/numbering.xml").trim_start_matches('/').to_string();
            work.new.insert(p.clone(), "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"></w:numbering>".into());
            let rel = format!("{folder}/_rels/{name}.rels").trim_start_matches('/').to_string();
            let s = work.get(&rel).ok_or("a part is missing")?;
            let at = Tree::new(s)?.els[0].close;
            let id = (1..).map(|i| format!("rIdNum{i}")).find(|i| !s.contains(i.as_str())).unwrap_or_default();
            work.edit(&rel, vec![put(at, format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>"))])?;
            let s = work.get("[Content_Types].xml").ok_or("a part is missing")?;
            let at = Tree::new(s)?.els[0].close;
            work.edit("[Content_Types].xml", vec![put(at, format!("<Override PartName=\"/{p}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>"))])?;
            p
        }
    };
    let s = work.get(&part).ok_or("a part is missing")?.to_string();
    let t = Tree::new(&s)?;
    let id = |k: usize, a: &str| t.attr(k, a).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    let want = if ordered { "decimal" } else { "bullet" };
    // pandoc makes a list whose sign is a space: nobody sees its points.
    let is = |k: &usize| {
        let of = |n: &str| t.kid(*k, "w:lvl").and_then(|l| t.kid(l, n)).and_then(|f| t.attr(f, "w:val"));
        of("w:numFmt").as_deref() == Some(want) && of("w:lvlText").is_some_and(|x| !x.trim().is_empty())
    };
    let kinds: Vec<usize> = t.kids(0).filter(|k| t.name(*k) == "w:abstractNum").collect();
    let nums: Vec<usize> = t.kids(0).filter(|k| t.name(*k) == "w:num").collect();
    let kind_of = |k: usize| t.kid(k, "w:abstractNumId").and_then(|a| t.attr(a, "w:val"));
    let mut e = Vec::new();
    let kind = match kinds.iter().copied().find(is) {
        Some(k) => t.attr(k, "w:abstractNumId").unwrap_or_default(),
        None => {
            let n = kinds.iter().map(|k| id(*k, "w:abstractNumId") + 1).max().unwrap_or(0).to_string();
            let levels: String = (0..3)
                .map(|l| {
                    let sign = if ordered { format!("%{}.", l + 1) } else { ["•", "◦", "▪"][l].to_string() };
                    format!("<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{want}\"/><w:lvlText w:val=\"{sign}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>", 720 * (l + 1))
                })
                .collect();
            // Lists come before the numbers that use them.
            let at = kinds.last().map(|k| t.els[*k].end).or(nums.first().map(|k| t.els[*k].start)).unwrap_or(t.els[0].close);
            e.push(put(at, format!("<w:abstractNum w:abstractNumId=\"{n}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{levels}</w:abstractNum>")));
            n
        }
    };
    if let Some(k) = nums.iter().find(|k| !fresh && kind_of(**k).as_ref() == Some(&kind)) {
        return Ok(t.attr(*k, "w:numId").unwrap_or_default());
    }
    let n = nums.iter().map(|k| id(*k, "w:numId") + 1).max().unwrap_or(1).to_string();
    let start = if ordered { "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride>" } else { "" };
    let at = nums.last().map(|k| t.els[*k].end).or(t.kid(0, "w:numIdMacAtCleanup").map(|k| t.els[k].start)).unwrap_or(t.els[0].close);
    e.push(put(at, format!("<w:num w:numId=\"{n}\"><w:abstractNumId w:val=\"{kind}\"/>{start}</w:num>")));
    work.edit(&part, e)?;
    Ok(n)
}

fn num_pr(id: &str, level: usize) -> (&'static str, String) {
    ("w:numPr", format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"))
}

/// The list of points right before or after a paragraph: its properties.
fn word_neighbour(w: &Word, i: usize, work: &Work, main: &str, ordered: bool) -> Option<String> {
    let t = &w.t;
    let now: Parts = work.old.clone();
    let part = rels(&now, main).into_values().find(|r| r.0 == "numbering")?.1;
    let n = Tree::new(now.get(&part)?).ok()?;
    let up = t.els[w.paras[i].el].up;
    let side = [Some(i), i.checked_sub(1), Some(i + 1)];
    side.into_iter().flatten().filter_map(|j| w.paras.get(j)).filter(|p| p.kind == Kind::Item && t.els[p.el].up == up).find_map(|p| {
        let k = t.kid(t.kid(p.el, "w:pPr")?, "w:numPr")?;
        let id = t.attr(t.kid(k, "w:numId")?, "w:val")?;
        let num = n.kids(0).find(|x| n.name(*x) == "w:num" && n.attr(*x, "w:numId").as_ref() == Some(&id))?;
        let kind = n.attr(n.kid(num, "w:abstractNumId")?, "w:val")?;
        let a = n.kids(0).find(|x| n.name(*x) == "w:abstractNum" && n.attr(*x, "w:abstractNumId").as_ref() == Some(&kind))?;
        let l = t.kid(k, "w:ilvl").and_then(|l| t.attr(l, "w:val")).unwrap_or("0".into());
        let l = n.kids(a).find(|x| n.name(*x) == "w:lvl" && n.attr(*x, "w:ilvl").as_ref() == Some(&l))?;
        let fmt = n.attr(n.kid(l, "w:numFmt")?, "w:val")?;
        let seen = n.kid(l, "w:lvlText").and_then(|x| n.attr(x, "w:val")).is_some_and(|x| !x.trim().is_empty());
        (seen && (fmt == "bullet") != ordered).then(|| props(w.ppr(p.el), "w:pPr", &PPR, &["w:sectPr", "w:pPrChange", "w:rPr", "w:pageBreakBefore"], &[]).ok())?
    })
}

/// Makes a whole paragraph a heading, a point of a list, or normal text.
fn word_kind(w: &Word, i: usize, head: Option<u8>, bullet: bool, work: &mut Work, main: &str, styles: Option<&str>) -> R<Vec<Edit>> {
    let t = &w.t;
    let p = &w.paras[i];
    let old = w.ppr(p.el);
    if head.is_some_and(|n| p.kind == Kind::Heading(n)) || (head.is_none() && !bullet && p.kind == Kind::Plain && !old.contains("<w:pStyle")) {
        return Err(same_look());
    }
    let was_item = p.kind == Kind::Item;
    let mut e = Vec::new();
    let new = if let Some(n) = head {
        let id = word_heading(w, n, work, styles)?;
        // A size or font of the text itself would hide the look of the heading, as in Word when a
        // style is given: what more than half of the text has goes.
        let all = p.pieces.len();
        let mut runs: BTreeMap<usize, usize> = BTreeMap::new();
        p.pieces.iter().for_each(|c| *runs.entry(w.run(c)).or_default() += 1);
        let most: Vec<&str> = ["w:rFonts", "w:sz", "w:szCs", "w:color"].into_iter().filter(|n| runs.iter().filter(|(r, _)| t.kid(**r, "w:rPr").and_then(|x| t.kid(x, n)).is_some()).map(|x| x.1).sum::<usize>() * 2 > all).collect();
        for r in runs.keys() {
            if let Some(k) = t.kid(*r, "w:rPr") {
                let new = props(t.text(k), "w:rPr", &RPR, &most, &[])?;
                if new != t.text(k) {
                    e.push(swap(t.els[k].start..t.els[k].end, new));
                }
            }
        }
        let mut out = vec!["w:numPr", "w:outlineLvl"];
        if was_item {
            out.push("w:ind");
        }
        props(old, "w:pPr", &PPR, &out, &[("w:pStyle", format!("<w:pStyle w:val=\"{}\"/>", esc(&id)))])?
    } else if bullet {
        // An item with a number becomes a point; one with a point stays.
        let same = word_neighbour(w, i, work, main, false);
        if was_item && same.is_some() && word_is_point(w, i, work, main) {
            return Err(same_look());
        }
        let style = w.styles.iter().find(|s| s.name == "list bullet" && s.num).map(|s| s.id.clone());
        match (same, style) {
            (Some(n), _) if !was_item => {
                let n = Tree::new(&n)?;
                let take = |k: &str| n.kid(0, k).map(|x| n.text(x).to_string());
                let new: Vec<(&str, String)> = ["w:pStyle", "w:numPr", "w:ind", "w:spacing", "w:contextualSpacing"].into_iter().filter_map(|k| Some((k, take(k)?))).collect();
                props(old, "w:pPr", &PPR, &["w:pStyle", "w:outlineLvl", "w:ind"], &new)?
            }
            (_, Some(id)) => props(old, "w:pPr", &PPR, &["w:numPr", "w:outlineLvl", "w:ind"], &[("w:pStyle", format!("<w:pStyle w:val=\"{}\"/>", esc(&id)))])?,
            _ => {
                let id = word_list(work, main, false, false)?;
                let drop: &[&str] = if matches!(p.kind, Kind::Heading(_)) { &["w:pStyle", "w:outlineLvl", "w:ind"] } else { &["w:outlineLvl", "w:ind"] };
                props(old, "w:pPr", &PPR, drop, &[num_pr(&id, 0)])?
            }
        }
    } else {
        props(old, "w:pPr", &PPR, if was_item { &["w:pStyle", "w:numPr", "w:outlineLvl", "w:ind"] } else { &["w:pStyle", "w:numPr", "w:outlineLvl"] }, &[])?
    };
    e.push(match t.kid(p.el, "w:pPr") {
        Some(k) => swap(t.els[k].start..t.els[k].end, new),
        None => put(t.els[p.el].open, new),
    });
    Ok(e)
}

fn word_is_point(w: &Word, i: usize, work: &Work, main: &str) -> bool {
    // The neighbour search looks at the paragraph itself first.
    word_neighbour(w, i, work, main, false).is_some_and(|n| Some(n) == props(w.ppr(w.paras[i].el), "w:pPr", &PPR, &["w:sectPr", "w:pPrChange", "w:rPr", "w:pageBreakBefore"], &[]).ok())
}

fn word_spans(rpr: &str, s: &[Span], bold: bool) -> R<String> {
    s.iter().map(|x| Ok(word_run(&props(rpr, "w:rPr", &RPR, &[], &look(x.bold || bold, x.italic, false))?, &x.text))).collect()
}

fn word_blocks(w: &Word, b: &[Block], after: Option<usize>, at: usize, work: &mut Work, main: &str, styles: Option<&str>) -> R<String> {
    let (ppr, rpr) = w.model(after)?;
    let t = &w.t;
    let (mut out, mut lists) = (String::new(), [None::<String>, None]);
    // Points that go on in a list look like the point before them.
    let point = after.map(|i| &w.paras[i]).filter(|p| p.kind == Kind::Item).map(|p| w.font(p, true)).transpose()?;
    let mut last_table = false;
    for (n, x) in b.iter().enumerate() {
        last_table = matches!(x, Block::Table(_));
        if !matches!(x, Block::Item { .. }) {
            lists = [None, None];
        }
        out += &match x {
            Block::Para(s) => format!("<w:p>{ppr}{}</w:p>", word_spans(&rpr, s, false)?),
            Block::Head(n, s) => {
                let id = word_heading(w, *n, work, styles)?;
                format!("<w:p><w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>{}</w:p>", esc(&id), word_spans("", s, false)?)
            }
            Block::Item { ordered, level, text } => {
                let k = *ordered as usize;
                if lists[k].is_none() {
                    // Right after a point of the same kind the list goes on.
                    let near = after.filter(|_| n == 0).filter(|i| w.paras[*i].kind == Kind::Item).and_then(|i| word_neighbour(w, i, work, main, *ordered));
                    lists[k] = Some(match near {
                        Some(p) => p,
                        None => {
                            let id = word_list(work, main, *ordered, *ordered)?;
                            props(&ppr, "w:pPr", &PPR, &["w:ind"], &[num_pr(&id, 0)])?
                        }
                    });
                }
                let p = lists[k].clone().unwrap_or_default();
                let p = if *level > 0 {
                    let id = Tree::new(&p).ok().and_then(|t| t.kid(0, "w:numPr").and_then(|k| t.kid(k, "w:numId")).and_then(|k| t.attr(k, "w:val"))).unwrap_or_default();
                    props(&p, "w:pPr", &PPR, &["w:ind"], &[num_pr(&id, *level)])?
                } else {
                    p
                };
                format!("<w:p>{p}{}</w:p>", word_spans(point.as_ref().unwrap_or(&rpr), text, false)?)
            }
            Block::Table(rows) => {
                // Like the tables that are there.
                let like = (0..t.els.len()).rev().find(|k| t.name(*k) == "w:tbl").and_then(|k| t.kid(k, "w:tblPr"));
                let take = |k: &str| like.and_then(|l| t.kid(l, k)).map(|x| t.text(x).to_string()).unwrap_or_default();
                let (mut style, mut lines, margin) = (take("w:tblStyle"), take("w:tblBorders"), take("w:tblCellMar"));
                if style.is_empty() && lines.is_empty() {
                    let part = styles.and_then(|s| work.get(s)).unwrap_or("");
                    if part.contains("w:styleId=\"TableGrid\"") {
                        style = "<w:tblStyle w:val=\"TableGrid\"/>".into();
                    } else {
                        lines = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|s| format!("<w:{s} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>")).collect();
                        lines = format!("<w:tblBorders>{lines}</w:tblBorders>");
                    }
                }
                let wide = rows[0].len();
                let each = 9000 / wide.max(1);
                let cell = |s: &[Span], head: bool| -> R<String> { Ok(format!("<w:tc><w:tcPr><w:tcW w:w=\"{each}\" w:type=\"dxa\"/></w:tcPr><w:p>{}</w:p></w:tc>", word_spans(&rpr, s, head)?)) };
                let mut x = format!("<w:tbl><w:tblPr>{style}<w:tblW w:w=\"0\" w:type=\"auto\"/>{lines}{margin}</w:tblPr><w:tblGrid>{}</w:tblGrid>", format!("<w:gridCol w:w=\"{each}\"/>").repeat(wide));
                for (i, r) in rows.iter().enumerate() {
                    x += &format!("<w:tr>{}{}</w:tr>", if i == 0 { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" }, r.iter().map(|c| cell(c, i == 0)).collect::<R<String>>()?);
                }
                x + "</w:tbl>" + if matches!(b.get(n + 1), Some(Block::Table(_))) { "<w:p/>" } else { "" }
            }
        };
    }
    // A table needs a paragraph after it.
    if last_table && !t.s[at..].starts_with("<w:p ") && !t.s[at..].starts_with("<w:p>") {
        out += "<w:p/>";
    }
    // Two tables in a row would become one.
    if after.is_none() && matches!(b.first(), Some(Block::Table(_))) && t.s[..at].ends_with("</w:tbl>") {
        out = format!("<w:p/>{out}");
    }
    Ok(out)
}

// ---------- LibreOffice: changing ----------

/// Styles that an edit adds to `content.xml`.
struct Added<'a> {
    o: &'a Odt<'a>,
    xml: String,
    n: u32,
    /// Properties of the text styles made here.
    made: BTreeMap<String, String>,
}

impl Added<'_> {
    fn name(&mut self) -> String {
        loop {
            self.n += 1;
            let n = format!("AG{}", self.n);
            if !self.o.t.s.contains(&format!("\"{n}\"")) {
                return n;
            }
        }
    }
    /// The same style without bold, italic, underline and so on.
    fn unmarked(&mut self, name: String) -> String {
        const MARKS: [&str; 14] = [
            "fo:font-weight", "style:font-weight-asian", "style:font-weight-complex", "fo:font-style", "style:font-style-asian", "style:font-style-complex", "style:text-underline-style", "style:text-underline-width", "style:text-underline-color", "style:text-line-through-style",
            "style:text-line-through-type", "fo:background-color", "style:text-position", "fo:text-transform",
        ];
        let t = &self.o.t;
        let Some((k, x)) = self.o.auto(&name).and_then(|k| Some((k, t.kid(k, "style:text-properties")?))) else { return name };
        let new = MARKS.iter().fold(t.tag(x).to_string(), |tag, m| with_attr(&tag, m, None));
        if new == t.tag(x) {
            return name;
        }
        let n = self.name();
        let (e, i) = (&t.els[k], &t.els[x]);
        self.xml += &format!("{}{}{new}{}", with_attr(t.tag(k), "style:name", Some(&n)), &t.s[e.open..i.start], &t.s[i.open..e.end]);
        self.made.insert(n.clone(), new);
        n
    }
    fn text(&mut self, bold: bool, italic: bool, underline: bool, base: Option<&str>) -> String {
        let n = self.name();
        // The look of a span that this document made comes along.
        let more = base.and_then(|b| self.made.get(b).cloned().or_else(|| self.o.auto(b).and_then(|k| self.o.t.kid(k, "style:text-properties")).map(|k| self.o.t.tag(k).to_string())));
        let mut p = more.unwrap_or("<style:text-properties/>".into());
        let mut set = |k: &str, v: &str| p = with_attr(&p, k, Some(v));
        for (on, a, v) in [(bold, "font-weight", "bold"), (italic, "font-style", "italic")] {
            if on {
                set(&format!("fo:{a}"), v);
                set(&format!("style:{a}-asian"), v);
                set(&format!("style:{a}-complex"), v);
            }
        }
        if underline {
            set("style:text-underline-style", "solid");
            set("style:text-underline-width", "auto");
            set("style:text-underline-color", "font-color");
        }
        self.xml += &format!("<style:style style:name=\"{n}\" style:family=\"text\">{}/></style:style>", p.trim_end_matches(['/', '>']));
        n
    }
    fn list(&mut self, ordered: bool) -> String {
        let n = self.name();
        let space = |l: usize| {
            let left = 0.635 * (l + 2) as f32;
            format!("<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:text-indent=\"-0.635cm\" fo:margin-left=\"{left}cm\"/></style:list-level-properties>")
        };
        let levels: String = (0..3)
            .map(|l| match ordered {
                true => format!("<text:list-level-style-number text:level=\"{}\" style:num-suffix=\".\" style:num-format=\"1\">{}</text:list-level-style-number>", l + 1, space(l)),
                false => format!("<text:list-level-style-bullet text:level=\"{}\" text:bullet-char=\"{}\">{}</text:list-level-style-bullet>", l + 1, ["•", "◦", "▪"][l], space(l)),
            })
            .collect();
        self.xml += &format!("<text:list-style style:name=\"{n}\">{levels}</text:list-style>");
        n
    }
    /// The edit that puts them into the file.
    fn done(self) -> R<Vec<Edit>> {
        if self.xml.is_empty() {
            return Ok(vec![]);
        }
        let t = &self.o.t;
        Ok(vec![match t.kid(0, "office:automatic-styles") {
            Some(k) if t.is_empty_tag(k) => swap(t.els[k].start..t.els[k].end, format!("<office:automatic-styles>{}</office:automatic-styles>", self.xml)),
            Some(k) => put(t.els[k].close, self.xml),
            None => put(t.els[t.kid(0, "office:body").ok_or("it has no text")?].start, format!("<office:automatic-styles>{}</office:automatic-styles>", self.xml)),
        }])
    }
}

fn odt(parts: &Parts, what: &What) -> R<(BTreeMap<String, String>, Edited)> {
    let get = |n: &str| parts.get(n).ok_or(No::Failed("it is damaged, or not what its name says".into()));
    let o = Odt::new(get("content.xml")?, get("styles.xml")?)?;
    let edits = o.t.first("text:tracked-changes").is_some_and(|k| !o.t.is_empty_tag(k) || o.t.attr(k, "text:track-changes").as_deref() == Some("true"));
    let mut work = Work { old: parts, new: BTreeMap::new() };
    let mut add = Added { o: &o, xml: String::new(), n: 0, made: BTreeMap::new() };
    let part = "content.xml";
    let (mut e, said) = match what {
        What::Edit { find: f, new } => {
            let h = find(&o.paras, f, "find")?;
            let p = &o.paras[h.para];
            settled(p, &h)?;
            let new = if h.bare { unmarked(new) } else { new.to_string() };
            let found: String = p.text().chars().skip(h.from).take(h.to - h.from).collect();
            if new == found {
                return Err(No::Arg("The new text is the same as the old one. Nothing was changed.".into()));
            }
            // Next to letters a space needs no element of its own.
            let before = h.from > 0 && !p.pieces[h.from - 1].c.is_whitespace();
            let after = p.pieces.get(h.to).is_some_and(|c| !c.c.is_whitespace());
            let core = new.trim_matches(' ');
            let edge = |on: bool, n: usize| if n == 1 && on { " ".to_string() } else { "<text:s/>".repeat(n) };
            let lead = new.len() - new.trim_start_matches(' ').len();
            let tail = if core.is_empty() { 0 } else { new.len() - new.trim_end_matches(' ').len() };
            let text = format!("{}{}{}", edge(before, lead), odf_esc(core), edge(after, tail));
            (replace(p, &h, &text)?, said(&What::Edit { find: f, new: &new }, Some(&p.text()), &found, false, edits)?)
        }
        What::Set { find: f, style } => {
            let h = find(&o.paras, f, "find")?;
            let p = &o.paras[h.para];
            settled(p, &h)?;
            let found: String = p.text().chars().skip(h.from).take(h.to - h.from).collect();
            let e = if matches!(*style, "bold" | "italic" | "underline") { odt_look(&o, p, &h, style, &mut add)? } else { odt_kind(&o, h.para, level(style), *style == "bullet", &mut work, &mut add)? };
            (e, said(what, Some(&p.text()), &found, false, edits)?)
        }
        What::Write { text, after } => {
            let h = after.map(|a| find(&o.paras, a, "after")).transpose()?.map(|h| h.para);
            let (b, odd) = blocks(text);
            let p = h.map(|i| o.paras[i].text());
            (odt_write(&o, &b, h, &mut work, &mut add)?, said(what, p.as_deref(), "", odd, edits)?)
        }
    };
    e.extend(add.done()?);
    work.edit(part, e)?;
    Ok((work.new, said))
}

fn odt_look(o: &Odt, p: &Para, h: &Hit, style: &str, add: &mut Added) -> R<Vec<Edit>> {
    let (a, v) = match style {
        "bold" => ("fo:font-weight", "bold"),
        "italic" => ("fo:font-style", "italic"),
        _ => ("style:text-underline-style", "solid"),
    };
    let t = &o.t;
    let has = |c: &Piece| t.around(c.el).take_while(|k| *k != p.el).any(|k| t.attr(k, "text:style-name").and_then(|s| o.auto(&s)).and_then(|s| t.kid(s, "style:text-properties")).and_then(|x| t.attr(x, a)).as_deref() == Some(v));
    let found = &p.pieces[h.from..h.to];
    if found.iter().all(has) {
        return Err(same_look());
    }
    let name = add.text(style == "bold", style == "italic", style == "underline", None);
    // Pieces that touch each other in one element get one span.
    let mut areas: Vec<(usize, Range<usize>)> = Vec::new();
    for c in found {
        let up = if c.fixed { t.els[c.el].up } else { c.el };
        match areas.last_mut() {
            Some((u, r)) if *u == up && (r.end == c.at.start || r.start == c.at.start || *r == c.at) => r.end = r.end.max(c.at.end),
            _ => areas.push((up, c.at.clone())),
        }
    }
    Ok(areas.into_iter().flat_map(|(_, r)| [put(r.start, format!("<text:span text:style-name=\"{name}\">")), put(r.end, "</text:span>")]).collect())
}

/// The name of the real heading style; it is added when the file has none.
fn odt_heading(work: &mut Work, n: u8) -> R<String> {
    let name = format!("Heading_20_{n}");
    let s = work.get("styles.xml").ok_or("it has no styles")?.to_string();
    let t = Tree::new(&s)?;
    let all = t.kid(0, "office:styles").ok_or("it has no styles")?;
    let has = |x: &str| t.kids(all).any(|k| t.attr(k, "style:name").as_deref() == Some(x));
    if has(&name) {
        return Ok(name);
    }
    if t.is_empty_tag(all) {
        return Err("it has no styles".into());
    }
    let base = if has("Heading") { "Heading" } else { "Standard" };
    let (size, top) = [("18pt", "0.42cm"), ("16pt", "0.35cm"), ("14pt", "0.25cm")][n as usize - 1];
    let next = if has("Text_20_body") { "Text_20_body" } else { "Standard" };
    let new = format!("<style:style style:name=\"{name}\" style:display-name=\"Heading {n}\" style:family=\"paragraph\" style:parent-style-name=\"{base}\" style:next-style-name=\"{next}\" style:default-outline-level=\"{n}\" style:class=\"text\"><style:paragraph-properties fo:margin-top=\"{top}\" fo:margin-bottom=\"0.21cm\" fo:keep-with-next=\"always\"/><style:text-properties fo:font-size=\"{size}\" fo:font-weight=\"bold\" style:font-size-asian=\"{size}\" style:font-weight-asian=\"bold\" style:font-size-complex=\"{size}\" style:font-weight-complex=\"bold\"/></style:style>");
    let at = t.els[all].close;
    work.edit("styles.xml", vec![put(at, new)])?;
    Ok(name)
}

/// The lists around a paragraph, from the inside out: list and item.
fn odt_lists(t: &Tree, p: usize) -> Vec<(usize, usize)> {
    let v: Vec<usize> = t.around(p).take_while(|k| !matches!(t.name(*k), "table:table-cell" | "draw:text-box" | "office:text")).collect();
    v.windows(2).filter(|w| t.name(w[0]) == "text:list-item" && t.name(w[1]) == "text:list").map(|w| (w[1], w[0])).collect()
}

/// Where new things go after an item of a list that is not in another list, with the list cut there.
fn after_item(t: &Tree, list: usize, item: usize, new: &str) -> Edit {
    let more = t.kids(list).any(|k| k > item && t.name(k) == "text:list-item");
    if !more {
        return put(t.els[list].end, new);
    }
    let open = with_attr(&with_attr(t.tag(list), "xml:id", None), "text:continue-numbering", Some("true"));
    put(t.els[item].end, format!("</text:list>{new}{open}"))
}

fn odt_kind(o: &Odt, i: usize, head: Option<u8>, bullet: bool, work: &mut Work, add: &mut Added) -> R<Vec<Edit>> {
    let t = &o.t;
    let p = &o.paras[i];
    let el = &t.els[p.el];
    let old = t.attr(p.el, "text:style-name").unwrap_or_default();
    if head.is_some_and(|n| p.kind == Kind::Heading(n)) || (head.is_none() && !bullet && p.kind == Kind::Plain) {
        return Err(same_look());
    }
    let lists = odt_lists(t, p.el);
    if bullet && !lists.is_empty() {
        if odt_ordered(o, work, lists[lists.len() - 1].0) != Some(true) {
            return Err(same_look());
        }
        return Err(No::Arg("This is an item of a numbered list. One item alone cannot become a point here. Tell the user.".into()));
    }
    let mut name = match head {
        Some(n) => odt_heading(work, n)?,
        None => o.model(Some(i)).0,
    };
    // A new page before the paragraph stays.
    if o.breaks(&old) {
        let k = o.auto(&old).unwrap_or(0);
        let mut tag = with_attr(t.tag(k), "style:parent-style-name", Some(&name));
        let n = add.name();
        tag = with_attr(&tag, "style:name", Some(&n));
        let br = t.kid(k, "style:paragraph-properties").and_then(|x| t.attr(x, "fo:break-before")).map(|b| format!("<style:paragraph-properties fo:break-before=\"{}\"/>", esc(&b))).unwrap_or_default();
        add.xml += &format!("{}>{br}</style:style>", tag.trim_end_matches(['/', '>']));
        name = n;
    }
    let kind = if head.is_some() { "text:h" } else { "text:p" };
    let mut tag = with_attr(t.tag(p.el), "text:style-name", Some(&name));
    tag = with_attr(&tag, "text:outline-level", head.map(|n| n.to_string()).as_deref());
    let tag = format!("<{kind}{}", &tag["<text:p".len()..]);
    let (open, close) = (swap(el.start..el.open, tag.clone()), swap(el.close..el.end, format!("</{kind}>")));
    if bullet {
        let style = odt_near_list(o, work, i, false).unwrap_or_else(|| add.list(false));
        return Ok(vec![put(el.start, format!("<text:list text:style-name=\"{style}\"><text:list-item>")), open, close, put(el.end, "</text:list-item></text:list>")]);
    }
    let Some((list, item)) = lists.first().copied() else { return Ok(vec![open, close]) };
    let rest: Vec<usize> = t.kids(item).filter(|k| *k != p.el).collect();
    let more = !rest.is_empty();
    if lists.len() > 1 || t.kids(item).next() != Some(p.el) || rest.into_iter().any(|k| t.name(k) != "text:list") {
        return Err(No::Arg("This is an item inside of another list or with more than one paragraph. It cannot be taken out here. Tell the user.".into()));
    }
    // Out of its list, which is cut there. The points below it stay.
    let whole = format!("{tag}{}</{kind}>", t.inner(p.el));
    let items: Vec<usize> = t.kids(list).filter(|k| t.name(*k) == "text:list-item").collect();
    let gone = swap(if more { el.start..el.end } else { t.els[item].start..t.els[item].end }, "");
    if items.len() == 1 && !more {
        return Ok(vec![swap(t.els[list].start..t.els[list].end, whole)]);
    }
    if items[0] == item {
        return Ok(vec![gone, put(t.els[list].start, whole)]);
    }
    if items[items.len() - 1] == item && !more {
        return Ok(vec![gone, put(t.els[list].end, whole)]);
    }
    let again = with_attr(&with_attr(t.tag(list), "xml:id", None), "text:continue-numbering", Some("true"));
    Ok(vec![put(t.els[item].start, format!("</text:list>{whole}{again}")), gone])
}

/// Does a list have numbers? `None` = its style is not known.
fn odt_ordered(o: &Odt, work: &Work, list: usize) -> Option<bool> {
    let name = o.t.attr(list, "text:style-name")?;
    let of = |t: &Tree| {
        let k = (0..t.els.len()).find(|k| t.name(*k) == "text:list-style" && t.attr(*k, "style:name").as_ref() == Some(&name))?;
        let first = t.kids(k).next()?;
        Some(t.name(first) == "text:list-level-style-number")
    };
    of(&o.t).or_else(|| of(&Tree::new(work.get("styles.xml")?).ok()?))
}

/// The style of a list of the same kind near paragraph `i`, else of any in the document.
fn odt_near_list(o: &Odt, work: &Work, i: usize, ordered: bool) -> Option<String> {
    let t = &o.t;
    let mut lists: Vec<usize> = (0..t.els.len()).filter(|k| t.name(*k) == "text:list" && t.attr(*k, "text:style-name").is_some()).collect();
    let here = o.paras.get(i).map_or(t.s.len(), |p| t.els[p.el].start);
    lists.sort_by_key(|k| t.els[*k].start.abs_diff(here));
    lists.into_iter().find(|k| odt_ordered(o, work, *k) == Some(ordered)).and_then(|k| t.attr(k, "text:style-name"))
}

fn odt_write(o: &Odt, b: &[Block], after: Option<usize>, work: &mut Work, add: &mut Added) -> R<Vec<Edit>> {
    let t = &o.t;
    let mut clean = |(s, x): (String, Option<String>)| (add.unmarked(s), x.map(|x| add.unmarked(x)));
    let (style, span) = clean(o.model(after));
    let point = after.map(|a| &o.paras[a]).filter(|p| p.kind == Kind::Item).map(|p| clean(o.own_look(p)));
    let line_in = |s: &[Span], bold: bool, add: &mut Added, span: &Option<String>| -> String {
        s.iter()
            .map(|x| {
                let text = odf_esc(&x.text);
                let name = if x.bold || bold || x.italic { Some(add.text(x.bold || bold, x.italic, false, span.as_deref())) } else { span.clone() };
                name.map_or(text.clone(), |n| format!("<text:span text:style-name=\"{}\">{text}</text:span>", esc(&n)))
            })
            .collect()
    };
    let line = |s: &[Span], bold: bool, add: &mut Added| line_in(s, bold, add, &span);
    let (mut out, mut i) = (String::new(), 0);
    // Points right after a point go into the same list.
    let home = after.map(|a| odt_lists(t, o.paras[a].el)).unwrap_or_default();
    let mut goes_on = String::new();
    while i < b.len() {
        match &b[i] {
            Block::Para(s) => out += &format!("<text:p text:style-name=\"{}\">{}</text:p>", esc(&style), line(s, false, add)),
            Block::Head(n, s) => out += &format!("<text:h text:style-name=\"{}\" text:outline-level=\"{n}\">{}</text:h>", odt_heading(work, *n)?, line_in(s, false, add, &None)),
            Block::Item { ordered, .. } => {
                let kind = *ordered;
                let mut items = String::new();
                let mut depth = 0;
                let first = i;
                let on = first == 0 && home.len() == 1 && odt_ordered(o, work, home[0].0) == Some(kind);
                let (style, span) = point.as_ref().filter(|_| on).cloned().unwrap_or((style.clone(), span.clone()));
                while let Some(Block::Item { ordered, level, text }) = b.get(i).filter(|x| matches!(x, Block::Item { ordered, .. } if *ordered == kind)) {
                    let _ = ordered;
                    let level = (*level).min(if i == first { 0 } else { depth + 1 });
                    if i > first {
                        items += &match level.cmp(&depth) {
                            std::cmp::Ordering::Greater => "<text:list>".to_string(),
                            std::cmp::Ordering::Equal => "</text:list-item>".to_string(),
                            std::cmp::Ordering::Less => format!("</text:list-item>{}", "</text:list></text:list-item>".repeat(depth - level)),
                        };
                    }
                    items += &format!("<text:list-item><text:p text:style-name=\"{}\">{}</text:p>", esc(&style), line_in(text, false, add, &span));
                    depth = level;
                    i += 1;
                }
                items += &format!("</text:list-item>{}", "</text:list></text:list-item>".repeat(depth));
                if on {
                    goes_on = items;
                } else {
                    // Another list with numbers starts at 1 again.
                    let near = odt_near_list(o, work, after.unwrap_or(usize::MAX), kind);
                    let name = near.unwrap_or_else(|| add.list(kind));
                    out += &format!("<text:list text:style-name=\"{}\">{items}</text:list>", esc(&name));
                }
                continue;
            }
            Block::Table(rows) => {
                let cell = add.name();
                add.xml += &format!("<style:style style:name=\"{cell}\" style:family=\"table-cell\"><style:table-cell-properties fo:padding=\"0.1cm\" fo:border=\"0.5pt solid #000000\"/></style:style>");
                let name = add.name();
                let row = |r: &Vec<Vec<Span>>, head: bool, add: &mut Added| {
                    let c: String = r.iter().map(|c| format!("<table:table-cell table:style-name=\"{cell}\" office:value-type=\"string\"><text:p text:style-name=\"{}\">{}</text:p></table:table-cell>", esc(&style), line(c, head, add))).collect();
                    format!("<table:table-row>{c}</table:table-row>")
                };
                let head = row(&rows[0], true, add);
                let rest: String = rows[1..].iter().map(|r| row(r, false, add)).collect();
                out += &format!("<table:table table:name=\"Table {name}\"><table:table-column table:number-columns-repeated=\"{}\"/><table:table-header-rows>{head}</table:table-header-rows>{rest}</table:table>", rows[0].len());
                if i + 1 == b.len() && after.is_none() {
                    out += &format!("<text:p text:style-name=\"{}\"/>", esc(&style));
                }
            }
        }
        i += 1;
    }
    let Some(a) = after else {
        let body = t.first("office:text").ok_or("it has no text")?;
        return Ok(vec![put(t.els[body].close, out)]);
    };
    let mut e = Vec::new();
    match home.last() {
        None => e.push(put(t.els[o.paras[a].el].end, out)),
        Some((list, item)) if goes_on.is_empty() => e.push(after_item(t, *list, *item, &out)),
        Some((_, item)) if out.is_empty() => e.push(put(t.els[*item].end, goes_on)),
        Some((list, item)) => {
            let mut x = after_item(t, *list, *item, &out);
            // Before the list is cut the new points come in.
            if x.at.start == t.els[*item].end {
                x.new = goes_on + &x.new;
            } else {
                e.push(put(t.els[*item].end, goes_on));
            }
            e.push(x);
        }
    }
    Ok(e)
}

// ---------- the check ----------

fn outline(doc: Doc, parts: &Parts) -> R<Vec<(String, Kind)>> {
    let of = |v: Vec<Para>| v.into_iter().map(|p| (p.text(), p.kind)).collect();
    Ok(if doc == Doc::Docx {
        let main = main_part(parts)?;
        let styles = rels(parts, &main).into_values().find(|r| r.0 == "styles").and_then(|r| parts.get(&r.1));
        of(Word::new(&parts[&main], styles.map(String::as_str))?.paras)
    } else {
        of(Odt::new(&parts["content.xml"], &parts["styles.xml"])?.paras)
    })
}

/// Reads the new file again: only what was asked may differ.
pub fn check(doc: Doc, old: &Parts, new: &Parts, what: &What, e: &Edited) -> R<()> {
    let (a, b) = (outline(doc, old)?, outline(doc, new)?);
    let one = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let (mut x, mut y) = (Converters::shape_of(doc, old).counts, Converters::shape_of(doc, new).counts);
    let changed: Vec<usize> = (0..a.len().min(b.len())).filter(|i| a[*i] != b[*i]).collect();
    let fine = match what {
        What::Edit { .. } => {
            let (found, put) = (e.texts[0].1.as_str(), if e.texts[1].1.starts_with("(nothing:") { "" } else { e.texts[1].1.as_str() });
            a.len() == b.len() && changed.len() == 1 && a[changed[0]].1 == b[changed[0]].1 && {
                let (was, now) = (&a[changed[0]].0, &b[changed[0]].0);
                was.match_indices(found).any(|(i, _)| one(&format!("{}{put}{}", &was[..i], &was[i + found.len()..])) == one(now))
            }
        }
        What::Set { style, .. } if matches!(*style, "bold" | "italic" | "underline") => a == b,
        What::Set { .. } => {
            (x.headings, x.items, y.headings, y.items) = (0, 0, 0, 0);
            a.len() == b.len() && changed.len() <= 1 && a.iter().zip(&b).all(|(p, q)| p.0 == q.0)
        }
        What::Write { .. } => {
            let lead = a.iter().zip(&b).take_while(|(p, q)| p == q).count();
            let tail = a.iter().rev().zip(b.iter().rev()).take_while(|(p, q)| p == q).count();
            let more = |p: u32, q: u32| q >= p;
            let grew = more(x.headings, y.headings) && more(x.items, y.items) && more(x.tables, y.tables) && more(x.table_heads, y.table_heads);
            (x.headings, x.items, x.tables, x.table_heads, y.headings, y.items, y.tables, y.table_heads) = (0, 0, 0, 0, 0, 0, 0, 0);
            grew && b.len() > a.len() && lead + tail >= a.len()
        }
    };
    if fine && x == y { Ok(()) } else { Err("more than the asked piece would change".into()) }
}

// ---------- Markdown files ----------

/// The one place of a text in a file: exact, else with other white space or quotes.
fn find_plain(t: &str, what: &str, arg: &str) -> R<Range<usize>> {
    if what.trim().is_empty() {
        return Err(No::Arg(format!("{arg} is empty. Use the exact text, as files.read shows it.")));
    }
    let many = |n: usize| No::Many(format!("The text in {arg} is in the file {n} times. Use a longer piece of it that is there once."));
    match t.matches(what).count() {
        0 => {}
        1 => return Ok(t.find(what).map(|i| i..i + what.len()).unwrap_or(0..0)),
        n => return Err(many(n)),
    }
    let places: Vec<usize> = t.char_indices().map(|x| x.0).chain([t.len()]).collect();
    let (text, at) = flat(t.chars(), true);
    let want = flat(what.trim().chars(), true).0;
    match hits(&text, &want).as_slice() {
        [] => Err(No::Missing(format!("The text in {arg} is not in the file. Read it with files.read, then use its exact text."))),
        [h] => Ok(places[at[*h]]..places[at[h + want.len() - 1] + 1]),
        v => Err(many(v.len())),
    }
}

pub fn markdown(t: &str, what: &What) -> R<Edited> {
    let br = if t.contains("\r\n") { "\r\n" } else { "\n" };
    let own = |s: &str| s.replace("\r\n", "\n").replace('\n', br);
    let line_start = |i: usize| t[..i].rfind('\n').map_or(0, |n| n + 1);
    let line_end = |i: usize| t[i..].find('\n').map_or(t.len(), |n| i + n).saturating_sub((t[i..].find('\n').is_some_and(|n| n > 0) && t[..i + t[i..].find('\n').unwrap_or(0)].ends_with('\r')) as usize);
    let special = |l: &str| l.trim().is_empty() || item(l).is_some() || l.trim_start().starts_with(['#', '|', '>']) || l.trim_start().starts_with("```");
    // The paragraph around a line: it can be written over several lines.
    let block = |i: usize| {
        let (mut a, mut b) = (line_start(i), line_end(i));
        if special(&t[a..b]) {
            return a..b;
        }
        while a > 0 && !special(&t[line_start(a - 1)..a].trim_end_matches(['\n', '\r'])) {
            a = line_start(a - 1);
        }
        while let Some(n) = t[b..].find('\n').map(|n| b + n + 1).filter(|n| *n < t.len() && !special(&t[*n..line_end(*n)])) {
            b = line_end(n);
        }
        a..b
    };
    let number = |i: usize| (t[..i].matches('\n').count() + 1).to_string();
    let (new, mut e) = match what {
        What::Edit { find: f, new } => {
            let r = find_plain(t, f, "find")?;
            if t[r.clone()] == **new {
                return Err(No::Arg("The new text is the same as the old one. Nothing was changed.".into()));
            }
            let mut e = said(what, None, &t[r.clone()], false, false)?;
            e.rows = vec![row("Line", number(r.start))];
            (apply(t, vec![swap(r, own(new))])?, e)
        }
        What::Write { text, after } => {
            if text.trim().is_empty() {
                return Err(No::Arg("text is empty.".into()));
            }
            let text = own(text.trim_matches(['\n', '\r']));
            let first = text.lines().next().unwrap_or("");
            // Points go on in their list, rows in their table; all else is a new paragraph.
            let joins = |l: &str| (item(l).is_some() && item(first).is_some()) || (l.trim_start().starts_with('|') && first.trim_start().starts_with('|') && !text.lines().nth(1).is_some_and(|x| x.contains("--")));
            let (at, para) = match after {
                None => (t.trim_end().len(), None),
                Some(a) => {
                    let r = find_plain(t, a, "after")?;
                    let b = block(r.end.max(1) - 1);
                    (b.end, Some(b))
                }
            };
            let last = &t[line_start(at)..at];
            let gap = if at == 0 { String::new() } else if joins(last) { br.to_string() } else { br.repeat(2) };
            let rest = &t[at..];
            let next = rest.trim_start_matches(['\n', '\r']);
            let tail = if next.is_empty() { if rest.is_empty() { br } else { "" } } else if rest.starts_with(&br.repeat(2)) || joins(last) && item(next.lines().next().unwrap_or("")).is_some() { "" } else { br };
            let e = said(what, para.map(|p| &t[p]), "", false, false)?;
            (apply(t, vec![put(at, format!("{gap}{text}{tail}"))])?, e)
        }
        What::Set { find: f, style } => {
            style_name(style)?;
            let r = find_plain(t, f, "find")?;
            let found = &t[r.clone()];
            let b = block(r.start);
            let old = &t[b.clone()];
            let mut e = said(what, Some(old), found, false, false)?;
            e.rows.insert(0, row("Line", number(r.start)));
            if *style == "underline" {
                return Err(No::Arg("Markdown has no underline. style must be one of: bold, italic, heading1, heading2, heading3, bullet, normal.".into()));
            }
            if matches!(*style, "bold" | "italic") {
                let m = if *style == "bold" { "**" } else { "*" };
                let (lead, tail) = (found.len() - found.trim_start().len(), found.len() - found.trim_end().len());
                let (a, z) = (r.start + lead, r.end - tail);
                let stars = |s: &str, back: bool| if back { s.len() - s.trim_end_matches('*').len() } else { s.len() - s.trim_start_matches('*').len() };
                let n = stars(&t[..a], true).min(stars(&t[z..], false)).max(stars(&t[a..z], false).min(stars(&t[a..z], true)));
                if n == 3 || n == m.len() {
                    return Err(same_look());
                }
                if t[a..z].contains("\n\n") {
                    return Err(No::Arg("find has more than one paragraph. Use text of one.".into()));
                }
                (apply(t, vec![put(a, m), put(z, m)])?, e)
            } else {
                if old.trim_start().starts_with(['|', '`']) {
                    return Err(No::Arg("This text is in a table or in code. It cannot be a heading or a point.".into()));
                }
                let one = old.lines().map(str::trim).collect::<Vec<_>>().join(" ");
                let bare = item(&one).map_or_else(|| one.trim_start_matches('#').trim_start().to_string(), |x| x.2.to_string());
                let is_item = item(old).is_some();
                let new = match level(style) {
                    Some(n) => format!("{} {bare}", "#".repeat(n as usize)),
                    None if *style == "bullet" => format!("- {bare}"),
                    None => bare,
                };
                if new == one || (*style == "normal" && !is_item && !old.trim_start().starts_with('#')) {
                    return Err(same_look());
                }
                // A heading and a paragraph stand alone; points stand together.
                let before = t[..b.start].trim_end_matches('\r').strip_suffix('\n').map_or("", |s| &s[s.rfind('\n').map_or(0, |n| n + 1)..]);
                let next = t[b.end..].trim_start_matches('\r').strip_prefix('\n').map_or("", |s| s.lines().next().unwrap_or(""));
                let apart = |l: &str| !l.trim().is_empty() && !(*style == "bullet" && item(l).is_some());
                let new = format!("{}{new}{}", if apart(before) { br } else { "" }, if apart(next) { br } else { "" });
                (apply(t, vec![swap(b, new)])?, e)
            }
        }
    };
    e.data = new.into();
    Ok(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(t: &str, w: What) -> Result<String, String> {
        markdown(t, &w).map(|e| String::from_utf8(e.data).unwrap()).map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn markdown_files_change_in_place() {
        let t = "# Letter\n\nDear Anna,\nthank you.\n\n- one\n- two\n\nBye\n";
        let set = |f, s| md(t, What::Set { find: f, style: s });
        let write = |x, a| md(t, What::Write { text: x, after: a });
        assert_eq!(md(t, What::Edit { find: "Anna,  thank", new: "Bo,\nthank" }).unwrap(), t.replace("Anna", "Bo"));
        assert!(md(t, What::Edit { find: "e", new: "x" }).unwrap_err().starts_with("Many"));
        assert!(md(t, What::Edit { find: "Otto", new: "x" }).unwrap_err().starts_with("Missing"));
        assert_eq!(set("Anna", "bold").unwrap(), t.replace("Anna", "**Anna**"));
        assert!(md("a **b** c", What::Set { find: "b", style: "bold" }).unwrap_err().contains("already"));
        assert_eq!(set("Bye", "heading2").unwrap(), t.replace("Bye", "## Bye"));
        assert_eq!(set("Letter", "normal").unwrap(), t.replace("# Letter", "Letter"));
        assert_eq!(set("two", "heading1").unwrap(), t.replace("- two", "\n# two"));
        assert_eq!(set("Bye", "bullet").unwrap(), t.replace("Bye", "- Bye"));
        assert!(set("Bye", "underline").unwrap_err().contains("no underline"));
        assert_eq!(write("PS: hi", None).unwrap(), format!("{t}\nPS: hi\n").replace("Bye\n\n", "Bye\n\n"));
        assert_eq!(write("- three", Some("two")).unwrap(), t.replace("- two\n", "- two\n- three\n"));
        assert_eq!(write("Text", Some("Anna")).unwrap(), t.replace("thank you.\n", "thank you.\n\nText\n"));
        assert_eq!(write("x", Some("Letter")).unwrap(), t.replace("# Letter\n", "# Letter\n\nx\n"));
        assert_eq!(md("", What::Write { text: "x", after: None }).unwrap(), "x\n");
    }

    #[test]
    fn text_of_the_model_is_read() {
        let (b, odd) = blocks("# Title\nDear **Anna**,\nhow *are* you?\n\n- a\n  - b\n1. c\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n2 * 3 * 4 and 5 [z](http://q)");
        assert!(odd);
        assert_eq!(b.len(), 7, "{b:#?}");
        assert!(matches!(&b[1], Block::Para(s) if s.len() == 5 && s[1].bold && s[2].text == ",\nhow " && s[3].italic));
        assert!(matches!(&b[3], Block::Item { ordered: false, level: 1, .. }) && matches!(&b[4], Block::Item { ordered: true, level: 0, .. }));
        assert!(matches!(&b[5], Block::Table(r) if r.len() == 2 && r[1][1][0].text == "2"));
        assert!(matches!(&b[6], Block::Para(s) if s.len() == 1 && s[0].text == "2 * 3 * 4 and 5 z (http://q)"));
        assert_eq!(unmarked("## **Total** cost\\."), "Total cost.");
    }

    #[test]
    fn word_keeps_its_order_of_properties() {
        let r = props("<w:rPr><w:rFonts/><w:b w:val=\"0\"/><w:sz/><w14:x/></w:rPr>", "w:rPr", &RPR, &["w:rFonts"], &look(true, false, true)).unwrap();
        assert_eq!(r, "<w:rPr><w:b/><w:bCs/><w:sz/><w:u w:val=\"single\"/><w14:x/></w:rPr>");
        assert_eq!(props("", "w:rPr", &RPR, &[], &[]).unwrap(), "");
    }
}
