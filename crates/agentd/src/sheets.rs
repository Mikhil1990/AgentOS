//! Spreadsheets as they are in the file (D74): reading all cells of an xlsx, ods or csv file, and
//! setting some of them without touching anything else. What formulas give is calculated by
//! LibreOffice (`convert.rs`); here it is only put in its place.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use crate::formula::{self, MAX_COL, MAX_ROW, a1};
use crate::xml::{Edit, Tree, apply, esc, put, swap, with_attr};

type R<T> = Result<T, String>;
pub type Parts = BTreeMap<String, String>;
/// Row and column, from 0.
pub type At = (u32, u32);

const MAX_CELLS: usize = 3_000_000;
/// Text of all cells together. Many cells can point to one long text, so a small file can hold far
/// more than fits in memory.
const MAX_CELL_TEXT: usize = 200_000_000;
pub const TOO_MUCH: &str = "its cells hold too much text";

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    #[default]
    Empty,
    Num,
    Text,
    Bool,
    Error,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cell {
    pub kind: Kind,
    /// As it is in the file.
    pub value: String,
    /// As a person sees it (only right for ods).
    pub shown: String,
    /// Without `=`, as Excel writes it.
    pub formula: Option<String>,
    pub note: Option<String>,
    pub style: String,
    /// ods: the attributes that hold the value.
    pub held: String,
}

impl Cell {
    /// The same result? Two programs write the last digits of a number in different ways.
    pub fn same(&self, o: &Cell) -> bool {
        let num = |c: &Cell| c.value.parse::<f64>().ok();
        self.kind == o.kind
            && (self.value == o.value
                || match (num(self), num(o)) {
                    (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-300),
                    _ => false,
                })
    }
    /// The same format.
    pub fn looks_like(&self, o: &Cell) -> bool {
        self.style == o.style
    }
    fn bytes(&self) -> usize {
        let long = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        self.value.len() + self.shown.len() + self.style.len() + self.held.len() + long(&self.formula) + long(&self.note)
    }
    fn is_error(&self) -> bool {
        self.kind == Kind::Error
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub cells: BTreeMap<At, Cell>,
    /// Merged cells and formulas for many cells: rows, columns, and whether it is a formula.
    pub joined: Vec<(Range<u32>, Range<u32>, bool)>,
    pub locked: bool,
}

impl Sheet {
    /// The last row and column with something in it.
    pub fn end(&self) -> Option<At> {
        let full = || self.cells.iter().filter(|(_, c)| c.kind != Kind::Empty || c.formula.is_some());
        Some((full().map(|c| c.0.0).max()?, full().map(|c| c.0.1).max()?))
    }
}

/// What a cell gets.
#[derive(Debug, Clone, PartialEq)]
pub enum New {
    Empty,
    Num(String),
    Text(String),
    /// Without `=`.
    Formula(String),
}

impl New {
    /// `007` stays a text, `7` is a number, `=…` is a formula.
    pub fn of(v: &str) -> R<New> {
        if v.is_empty() {
            return Ok(New::Empty);
        }
        if let Some(f) = v.strip_prefix('=') {
            return formula::check(f).map(New::Formula);
        }
        let t = v.trim();
        let d = t.strip_prefix('-').unwrap_or(t);
        let (whole, part) = d.split_once('.').unwrap_or((d, "0"));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        // More digits than a number can hold would be lost, as in a card or account number.
        let fits = whole.len() + d.split_once('.').map_or(0, |x| x.1.len()) <= 15;
        Ok(if digits(whole) && digits(part) && fits && (whole == "0" || !whole.starts_with('0')) { New::Num(t.to_string()) } else { New::Text(v.to_string()) })
    }
    pub fn kind(&self) -> &'static str {
        match self {
            New::Empty => "empty",
            New::Num(_) => "number",
            New::Text(_) => "text",
            New::Formula(_) => "formula",
        }
    }
}

/// What happens to one cell.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub set: Option<New>,
    /// A formula that so far was only a pointer to that of another cell.
    pub formula: Option<String>,
    /// The new result; `Some(None)` = none is known, so the old one goes.
    pub result: Option<Option<Cell>>,
}

pub type Changes = BTreeMap<At, Change>;

// ---------- the parts of an Excel file ----------

/// Kind and place of the parts that `part` points to, by id.
pub fn rels(parts: &Parts, part: &str) -> HashMap<String, (String, String)> {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    let mut out = HashMap::new();
    let path = if folder.is_empty() { format!("_rels/{name}.rels") } else { format!("{folder}/_rels/{name}.rels") };
    let Some(t) = parts.get(&path).and_then(|s| Tree::new(s).ok()) else { return out };
    for k in t.kids(0) {
        if let (Some(id), Some(kind), Some(to)) = (t.attr(k, "Id"), t.attr(k, "Type"), t.attr(k, "Target")) {
            let mut at: Vec<&str> = if to.starts_with('/') { vec![] } else { folder.split('/').filter(|p| !p.is_empty()).collect() };
            for p in to.split('/') {
                match p {
                    "" | "." => {}
                    ".." => drop(at.pop()),
                    p => at.push(p),
                }
            }
            out.insert(id, (kind.rsplit('/').next().unwrap_or("").to_string(), at.join("/")));
        }
    }
    out
}

/// The part that the file starts with, as `word/document.xml`.
pub fn main_part(parts: &Parts) -> R<String> {
    rels(parts, "").into_values().find(|r| r.0 == "officeDocument").map(|r| r.1).filter(|p| parts.contains_key(p)).ok_or_else(|| "it is damaged, or not what its name says".into())
}

/// The sheets of an Excel file in their order: name and part.
pub fn sheet_parts(parts: &Parts) -> R<Vec<(String, String)>> {
    let main = main_part(parts)?;
    let (t, rel) = (Tree::new(&parts[&main])?, rels(parts, &main));
    let list = t.kid(0, "sheets").ok_or("it has no sheets")?;
    // Sheets that hold only a chart have no cells.
    Ok(t.kids(list).filter_map(|k| Some((t.attr(k, "name")?, rel.get(&t.attr(k, "r:id")?).filter(|r| r.0 == "worksheet")?.1.clone()))).collect())
}

/// `B7` as in `r="B7"`.
fn place(r: &str) -> Option<At> {
    let (c, r) = formula::side(r)?;
    Some((r?.0, c?.0))
}

fn span(r: &str) -> Option<(Range<u32>, Range<u32>)> {
    let (a, b) = r.split_once(':').unwrap_or((r, r));
    let (a, b) = (place(a)?, place(b)?);
    Some((a.0..b.0 + 1, a.1..b.1 + 1))
}

/// The row elements with their numbers; a missing number is the next one.
fn xlsx_rows(t: &Tree) -> Vec<(u32, usize)> {
    let mut n = 0;
    let Some(d) = t.kid(0, "sheetData") else { return vec![] };
    t.kids(d)
        .filter(|k| t.name(*k) == "row")
        .map(|k| {
            n = t.attr(k, "r").and_then(|r| r.parse::<u32>().ok()).filter(|r| *r > 0).map_or(n, |r| r - 1);
            n += 1;
            (n - 1, k)
        })
        .collect()
}

fn xlsx_cells(t: &Tree, row: usize) -> Vec<(u32, usize)> {
    let mut n = 0;
    t.kids(row)
        .filter(|k| t.name(*k) == "c")
        .map(|k| {
            n = t.attr(k, "r").and_then(|r| place(&r)).map_or(n, |r| r.1);
            n += 1;
            (n - 1, k)
        })
        .collect()
}

/// Text of `t` elements, without the reading aids of Japanese.
fn rich(t: &Tree, i: usize) -> String {
    t.all(i).filter(|k| t.name(*k) == "t" && !t.around(*k).any(|a| t.name(a) == "rPh")).map(|k| crate::shape::entities(t.inner(k))).collect()
}

pub fn read_xlsx(parts: &Parts) -> R<Vec<Sheet>> {
    let main = main_part(parts)?;
    let shared: Vec<String> = match rels(parts, &main).into_values().find(|r| r.0 == "sharedStrings").and_then(|r| parts.get(&r.1)) {
        Some(s) => {
            let t = Tree::new(s)?;
            t.kids(0).filter(|k| t.name(*k) == "si").map(|k| rich(&t, k)).collect()
        }
        None => vec![],
    };
    let (mut out, mut count, mut bytes) = (Vec::new(), 0, 0usize);
    for (name, part) in sheet_parts(parts)? {
        let t = Tree::new(parts.get(&part).ok_or("a sheet is missing")?)?;
        let mut s = Sheet { name, ..Sheet::default() };
        let mut masters: HashMap<String, (At, String)> = HashMap::new();
        for (r, row) in xlsx_rows(&t) {
            for (c, k) in xlsx_cells(&t, row) {
                let v = t.kid(k, "v").map(|v| crate::shape::entities(t.inner(v)));
                let kind = t.attr(k, "t").unwrap_or_default();
                let mut cell = Cell { style: t.attr(k, "s").unwrap_or_default(), ..Cell::default() };
                (cell.kind, cell.value) = match (kind.as_str(), v) {
                    ("inlineStr", _) => (Kind::Text, t.kid(k, "is").map(|i| rich(&t, i)).unwrap_or_default()),
                    (_, None) => (Kind::Empty, String::new()),
                    ("s", Some(v)) => (Kind::Text, v.trim().parse::<usize>().ok().and_then(|n| shared.get(n)).cloned().ok_or("a text of a cell is missing")?),
                    ("str", Some(v)) => (Kind::Text, v),
                    ("b", Some(v)) => (Kind::Bool, v),
                    ("e", Some(v)) => (Kind::Error, v),
                    ("d", Some(v)) => (Kind::Text, v),
                    (_, Some(v)) => (Kind::Num, v),
                };
                cell.shown = cell.value.clone();
                if let Some(f) = t.kid(k, "f") {
                    let text = crate::shape::entities(t.inner(f));
                    cell.formula = Some(match t.attr(f, "t").as_deref() {
                        Some("shared") => {
                            let si = t.attr(f, "si").unwrap_or_default();
                            match masters.get(&si) {
                                Some(((mr, mc), m)) if text.is_empty() => formula::shifted(m, r as i64 - *mr as i64, c as i64 - *mc as i64).unwrap_or_default(),
                                _ => {
                                    masters.insert(si, ((r, c), text.clone()));
                                    text
                                }
                            }
                        }
                        Some("array" | "dataTable") => {
                            if let Some((rows, cols)) = t.attr(f, "ref").and_then(|r| span(&r)) {
                                s.joined.push((rows, cols, true));
                            }
                            text
                        }
                        _ => text,
                    });
                }
                count += 1;
                if count > MAX_CELLS || r >= MAX_ROW || c >= MAX_COL {
                    return Err("it has too many cells".into());
                }
                bytes += cell.bytes();
                if bytes > MAX_CELL_TEXT {
                    return Err(TOO_MUCH.into());
                }
                s.cells.insert((r, c), cell);
            }
        }
        if let Some(m) = t.kid(0, "mergeCells") {
            s.joined.extend(t.kids(m).filter_map(|k| span(&t.attr(k, "ref")?)).map(|(r, c)| (r, c, false)));
        }
        s.locked = t.kid(0, "sheetProtection").is_some_and(|p| matches!(t.attr(p, "sheet").as_deref(), Some("1" | "true")));
        out.push(s);
    }
    Ok(out)
}

// ---------- ods ----------

fn repeat(t: &Tree, i: usize, k: &str) -> u32 {
    t.attr(i, k).and_then(|n| n.parse().ok()).unwrap_or(1).max(1)
}
const REP_ROW: &str = "table:number-rows-repeated";
const REP_COL: &str = "table:number-columns-repeated";

/// The rows of a table, also those in groups: first number, how often, element.
fn ods_rows(t: &Tree, table: usize) -> Vec<(u32, u32, usize)> {
    let (mut out, mut n) = (Vec::new(), 0u32);
    let mut todo: Vec<usize> = t.kids(table).collect();
    todo.reverse();
    while let Some(k) = todo.pop() {
        match t.name(k) {
            "table:table-row" => {
                let r = repeat(t, k, REP_ROW);
                out.push((n, r, k));
                n = n.saturating_add(r);
            }
            "table:table-header-rows" | "table:table-row-group" | "table:table-rows" => {
                let mut v: Vec<usize> = t.kids(k).collect();
                v.reverse();
                todo.extend(v);
            }
            _ => {}
        }
    }
    out
}

fn ods_cells(t: &Tree, row: usize) -> Vec<(u32, u32, usize)> {
    let mut n = 0u32;
    t.kids(row)
        .filter(|k| matches!(t.name(*k), "table:table-cell" | "table:covered-table-cell"))
        .map(|k| {
            let r = repeat(t, k, REP_COL);
            n = n.saturating_add(r);
            (n - r, r, k)
        })
        .collect()
}

/// The text of the paragraphs in an element.
fn lines(t: &Tree, i: usize) -> String {
    t.kids(i).filter(|k| t.name(*k) == "text:p").map(|p| odf_text(t, p)).collect::<Vec<_>>().join("\n")
}

/// Text of a paragraph, with spaces and line breaks that have elements of their own.
pub fn odf_text(t: &Tree, p: usize) -> String {
    let mut out = String::new();
    let mut from = t.els[p].open;
    let raw = |r: Range<usize>| crate::shape::entities(&t.s[r]);
    for k in t.kids(p) {
        out += &raw(from..t.els[k].start);
        match t.name(k) {
            "text:s" => out += &" ".repeat(repeat(t, k, "text:c").min(1000) as usize),
            "text:tab" => out.push('\t'),
            "text:line-break" => out.push('\n'),
            "office:annotation" | "text:note" => {}
            _ => out += &odf_text(t, k),
        }
        from = t.els[k].end;
    }
    out + &raw(from..t.els[p].close)
}

const HELD: [&str; 8] = ["office:value-type", "office:value", "office:date-value", "office:time-value", "office:boolean-value", "office:string-value", "office:currency", "calcext:value-type"];

fn ods_tables(t: &Tree) -> R<Vec<usize>> {
    let b = t.first("office:spreadsheet").ok_or("it is not a spreadsheet")?;
    Ok(t.kids(b).filter(|k| t.name(*k) == "table:table").collect())
}

pub fn read_ods(content: &str) -> R<Vec<Sheet>> {
    let t = Tree::new(content)?;
    let (mut out, mut count, mut bytes) = (Vec::new(), 0, 0usize);
    for table in ods_tables(&t)? {
        let mut s = Sheet { name: t.attr(table, "table:name").unwrap_or_default(), locked: t.attr(table, "table:protected").as_deref() == Some("true"), ..Sheet::default() };
        for (r, rn, row) in ods_rows(&t, table) {
            for (c, cn, k) in ods_cells(&t, row) {
                let vt = t.attr(k, "office:value-type");
                let shown = lines(&t, k);
                let value = ["office:value", "office:date-value", "office:time-value", "office:boolean-value", "office:string-value"].iter().find_map(|a| t.attr(k, a));
                let error = t.attr(k, "calcext:value-type").as_deref() == Some("error");
                let cell = Cell {
                    kind: match vt.as_deref() {
                        _ if error => Kind::Error,
                        None => Kind::Empty,
                        Some("string") => Kind::Text,
                        Some("boolean") => Kind::Bool,
                        Some(_) => Kind::Num,
                    },
                    value: if error { shown.clone() } else { value.unwrap_or_else(|| shown.clone()) },
                    formula: t.attr(k, "table:formula").map(|f| formula::from_odf(&f)),
                    note: t.kid(k, "office:annotation").map(|a| lines(&t, a)),
                    style: t.attr(k, "table:style-name").unwrap_or_default(),
                    held: HELD.iter().filter_map(|a| Some(format!(" {a}=\"{}\"", esc(&t.attr(k, a)?)))).collect(),
                    shown,
                };
                let far = |a: &str| t.attr(k, a).and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0).unwrap_or(1);
                for (rows, cols, f) in [("table:number-rows-spanned", "table:number-columns-spanned", false), ("table:number-matrix-rows-spanned", "table:number-matrix-columns-spanned", true)] {
                    if far(rows) > 1 || far(cols) > 1 || (f && t.attr(k, rows).is_some()) {
                        s.joined.push((r..r.saturating_add(far(rows)), c..c.saturating_add(far(cols)), f));
                    }
                }
                if cell.kind == Kind::Empty && cell.formula.is_none() && cell.note.is_none() {
                    // Empty cells are only counted by their look, and there can be a million of them.
                    continue;
                }
                count += rn as usize * cn as usize;
                if count > MAX_CELLS {
                    return Err("it has too many cells".into());
                }
                bytes = bytes.saturating_add(cell.bytes().saturating_mul(rn as usize * cn as usize));
                if bytes > MAX_CELL_TEXT {
                    return Err(TOO_MUCH.into());
                }
                for r in r..r + rn {
                    for c in c..c + cn {
                        s.cells.insert((r, c), cell.clone());
                    }
                }
            }
        }
        out.push(s);
    }
    Ok(out)
}

// ---------- changes ----------

/// Repeated things that become different: the pieces before, between and after them.
fn split(at: u32, n: u32, own: &[u32], mut same: impl FnMut(u32) -> String, mut other: impl FnMut(u32) -> R<String>) -> R<String> {
    let (mut out, mut p) = (String::new(), at);
    for o in own {
        if *o > p {
            out += &same(o - p);
        }
        out += &other(*o)?;
        p = o + 1;
    }
    if p < at + n {
        out += &same(at + n - p);
    }
    Ok(out)
}

/// The element again with another number of repeats.
fn copies(t: &Tree, i: usize, k: &str, n: u32) -> String {
    let n = (n > 1).then(|| n.to_string());
    with_attr(t.tag(i), k, n.as_deref()) + &t.s[t.els[i].open..t.els[i].end]
}

/// One line of text or more, as paragraphs of a LibreOffice cell.
fn odf_lines(s: &str) -> String {
    s.split('\n').map(|l| format!("<text:p>{}</text:p>", odf_esc(l))).collect()
}

/// Spaces at the edge, and more than one, need an element; else they are lost.
pub fn odf_esc(t: &str) -> String {
    let mut out = String::new();
    let mut before = true;
    let n = t.chars().count();
    for (i, c) in t.chars().enumerate() {
        match c {
            ' ' if before || i + 1 == n => out += "<text:s/>",
            '\t' => out += "<text:tab/>",
            '\n' => out += "<text:line-break/>",
            '\r' => {}
            c => out += &esc(c.encode_utf8(&mut [0; 4])),
        }
        before = c.is_whitespace();
    }
    out
}

fn ods_cell(t: &Tree, k: Option<usize>, ch: &Change) -> String {
    let mut tag = k.map_or("<table:table-cell>".to_string(), |k| with_attr(t.tag(k), REP_COL, None));
    // Notes and pictures stay.
    let rest: String = k.map(|k| t.kids(k).filter(|c| t.name(*c) != "text:p").map(|c| t.text(c)).collect()).unwrap_or_default();
    let mut text: String = k.map(|k| t.kids(k).filter(|c| t.name(*c) == "text:p").map(|c| t.text(c)).collect()).unwrap_or_default();
    let clear = |tag: &mut String| HELD.iter().for_each(|a| *tag = with_attr(tag, a, None));
    let has = |tag: &str| tag.trim_end_matches(['/', '>']).len();
    if let Some(n) = &ch.set {
        clear(&mut tag);
        tag = with_attr(&tag, "table:formula", None);
        text = String::new();
        match n {
            New::Empty => {}
            New::Num(v) => {
                tag = with_attr(&with_attr(&tag, "office:value-type", Some("float")), "office:value", Some(v));
                text = odf_lines(v);
            }
            New::Text(v) => {
                tag = with_attr(&tag, "office:value-type", Some("string"));
                text = odf_lines(v);
            }
            New::Formula(f) => tag = with_attr(&tag, "table:formula", Some(&formula::to_odf(f))),
        }
    }
    if let Some(r) = &ch.result {
        clear(&mut tag);
        text = String::new();
        if let Some(r) = r {
            tag.insert_str(has(&tag), &r.held);
            text = odf_lines(&r.shown);
        }
    }
    let open = tag.trim_end_matches(['/', '>']).to_string();
    let name = open[1..].split_whitespace().next().unwrap_or("table:table-cell").to_string();
    if rest.is_empty() && text.is_empty() { format!("{open}/>") } else { format!("{open}>{rest}{text}</{name}>") }
}

/// One row again, with the changes of some columns.
fn ods_row(t: &Tree, row: usize, ch: &BTreeMap<u32, &Change>) -> R<String> {
    let tag = with_attr(t.tag(row), REP_ROW, None);
    let cells = ods_cells(t, row);
    let mut out = tag.trim_end_matches(['/', '>']).to_string() + ">";
    let mut end = 0;
    let mut from = t.els[row].open;
    for (c, n, k) in cells {
        out += &t.s[from..t.els[k].start];
        let own: Vec<u32> = ch.range(c..c + n).map(|x| *x.0).collect();
        out += &if own.is_empty() { t.text(k).to_string() } else { split(c, n, &own, |n| copies(t, k, REP_COL, n), |c| Ok(ods_cell(t, Some(k), ch[&c])))? };
        from = t.els[k].end;
        end = c + n;
    }
    out += &t.s[from..t.els[row].close.max(from)];
    for (c, x) in ch.range(end..) {
        match c - end {
            0 => {}
            1 => out += "<table:table-cell/>",
            n => out += &format!("<table:table-cell {REP_COL}=\"{n}\"/>"),
        }
        out += &ods_cell(t, None, x);
        end = c + 1;
    }
    Ok(out + "</table:table-row>")
}

/// `content.xml` with the changes in each sheet, by number.
pub fn set_ods(content: &str, all: &BTreeMap<usize, Changes>) -> R<String> {
    let t = Tree::new(content)?;
    let tables = ods_tables(&t)?;
    let mut edits = Vec::new();
    for (i, ch) in all {
        let table = *tables.get(*i).ok_or("the sheet is missing")?;
        let mut by_row: BTreeMap<u32, BTreeMap<u32, &Change>> = BTreeMap::new();
        for ((r, c), x) in ch {
            by_row.entry(*r).or_default().insert(*c, x);
        }
        let (mut end, mut last) = (0, None);
        for (r, n, k) in ods_rows(&t, table) {
            let own: Vec<u32> = by_row.range(r..r + n).map(|x| *x.0).collect();
            if !own.is_empty() {
                edits.push(swap(t.els[k].start..t.els[k].end, split(r, n, &own, |n| copies(&t, k, REP_ROW, n), |r| ods_row(&t, k, &by_row[&r]))?));
            }
            (end, last) = (r + n, Some(k));
        }
        let mut more = String::new();
        for (r, x) in by_row.range(end..) {
            match r - end {
                0 => {}
                1 => more += "<table:table-row><table:table-cell/></table:table-row>",
                n => more += &format!("<table:table-row {REP_ROW}=\"{n}\"><table:table-cell/></table:table-row>"),
            }
            let bare = Tree::new("<table:table-row></table:table-row>")?;
            more += &ods_row(&bare, 0, x)?;
            end = r + 1;
        }
        if !more.is_empty() {
            edits.push(put(t.els[last.ok_or("the sheet has no rows")?].end, more));
        }
    }
    apply(content, edits)
}

/// The formulas without their results, so that LibreOffice calculates them all.
pub fn bare_ods(content: &str) -> R<String> {
    let t = Tree::new(content)?;
    let mut e = Vec::new();
    for k in 0..t.els.len() {
        if t.name(k) == "table:table-cell" && t.attr(k, "table:formula").is_some() {
            let tag = HELD.iter().fold(t.tag(k).to_string(), |g, a| with_attr(&g, a, None));
            e.push(swap(t.els[k].start..t.els[k].open, tag));
            e.extend(t.kids(k).filter(|c| t.name(*c) == "text:p").map(|c| swap(t.els[c].start..t.els[c].end, "")));
        }
    }
    apply(content, e)
}

fn xlsx_cell(t: &Tree, k: Option<usize>, at: At, style: Option<String>, ch: &Change) -> String {
    let mut tag = match k {
        Some(k) => t.tag(k).trim_end_matches(['/', '>']).to_string() + ">",
        None => format!("<c r=\"{}\"{}>", a1(at.0, at.1), style.map(|s| format!(" s=\"{}\"", esc(&s))).unwrap_or_default()),
    };
    let part = |n: &str| k.and_then(|k| t.kid(k, n)).map(|i| t.text(i).to_string()).unwrap_or_default();
    let mut formula = match &ch.formula {
        Some(f) => format!("<f>{}</f>", esc(f)),
        None => part("f"),
    };
    let mut value = part("v") + &part("is");
    if let Some(n) = &ch.set {
        for a in ["t", "cm", "vm"] {
            tag = with_attr(&tag, a, None);
        }
        (formula, value) = match n {
            New::Empty => Default::default(),
            New::Num(v) => (String::new(), format!("<v>{v}</v>")),
            New::Text(v) => {
                tag = with_attr(&tag, "t", Some("inlineStr"));
                (String::new(), format!("<is><t xml:space=\"preserve\">{}</t></is>", esc(v)))
            }
            New::Formula(f) => (format!("<f>{}</f>", esc(f)), String::new()),
        };
    }
    if let Some(r) = &ch.result {
        let kind = r.as_ref().and_then(|r| match r.kind {
            Kind::Text => Some("str"),
            Kind::Bool => Some("b"),
            Kind::Error => Some("e"),
            _ => None,
        });
        tag = with_attr(&tag, "t", kind);
        value = r.as_ref().filter(|r| r.kind != Kind::Empty).map(|r| format!("<v>{}</v>", esc(&r.value))).unwrap_or_default();
    }
    if formula.is_empty() && value.is_empty() { format!("{}/>", tag.trim_end_matches('>')) } else { format!("{tag}{formula}{value}</c>") }
}

/// The look a new cell gets: that of its row, else that of its column.
fn xlsx_style(t: &Tree, row: Option<usize>, c: u32) -> Option<String> {
    let of_row = row.filter(|r| matches!(t.attr(*r, "customFormat").as_deref(), Some("1" | "true"))).and_then(|r| t.attr(r, "s"));
    of_row.or_else(|| {
        let cols = t.kid(0, "cols")?;
        let n = |k: usize, a: &str| t.attr(k, a).and_then(|v| v.parse::<u32>().ok());
        t.kids(cols).find(|k| n(*k, "min").is_some_and(|m| m <= c + 1) && n(*k, "max").is_some_and(|m| m > c)).and_then(|k| t.attr(k, "style"))
    })
}

/// One sheet of an Excel file with the changes.
pub fn set_xlsx(sheet: &str, ch: &Changes) -> R<String> {
    let t = Tree::new(sheet)?;
    let data = t.kid(0, "sheetData").ok_or("the sheet has no cells")?;
    let rows = xlsx_rows(&t);
    let mut by_row: BTreeMap<u32, Vec<(u32, &Change)>> = BTreeMap::new();
    ch.iter().for_each(|((r, c), x)| by_row.entry(*r).or_default().push((*c, x)));
    // Of what comes in new: a `<row/>` and `<sheetData/>` have no place inside.
    let mut edits: Vec<Edit> = Vec::new();
    let mut inside = |i: usize, at: Option<usize>, new: String| match t.is_empty_tag(i) {
        true => {
            let tag = t.tag(i).trim_end_matches(['/', '>']);
            edits.push(swap(t.els[i].start..t.els[i].end, format!("{tag}>{new}</{}>", t.name(i))));
        }
        false => edits.push(put(at.unwrap_or(t.els[i].close), new)),
    };
    let mut over = Vec::new();
    for (r, list) in by_row {
        match rows.iter().find(|x| x.0 == r) {
            Some((_, row)) => {
                let cells = xlsx_cells(&t, *row);
                // New cells at the same place go in as one piece.
                let mut fresh: BTreeMap<usize, String> = BTreeMap::new();
                for (c, x) in list {
                    match cells.iter().find(|y| y.0 == c) {
                        Some((_, k)) => over.push(swap(t.els[*k].start..t.els[*k].end, xlsx_cell(&t, Some(*k), (r, c), None, x))),
                        None => {
                            let at = cells.iter().find(|y| y.0 > c).map_or(t.els[*row].close, |y| t.els[y.1].start);
                            *fresh.entry(at).or_default() += &xlsx_cell(&t, None, (r, c), xlsx_style(&t, Some(*row), c), x);
                        }
                    }
                }
                fresh.into_iter().for_each(|(at, new)| inside(*row, Some(at), new));
            }
            None => {
                let cells: String = list.iter().map(|(c, x)| xlsx_cell(&t, None, (r, *c), xlsx_style(&t, None, *c), x)).collect();
                let at = rows.iter().find(|x| x.0 > r).map(|x| t.els[x.1].start);
                inside(data, at, format!("<row r=\"{}\">{cells}</row>", r + 1));
            }
        }
    }
    edits.extend(over);
    apply(sheet, edits)
}

pub fn bare_xlsx(sheet: &str) -> R<String> {
    let t = Tree::new(sheet)?;
    let e = (0..t.els.len()).filter(|k| t.name(*k) == "v" && t.kid(t.els[*k].up, "f").is_some()).map(|k| swap(t.els[k].start..t.els[k].end, "")).collect();
    apply(sheet, e)
}

/// When the cell holds a formula that other cells only point to, these get their own.
pub fn free_shared(sheet: &str, s: &Sheet, at: At, ch: &mut Changes) -> R<()> {
    let t = Tree::new(sheet)?;
    let f_of = |k: usize| t.kid(k, "f").filter(|f| t.attr(*f, "t").as_deref() == Some("shared"));
    let cells: Vec<(At, usize)> = xlsx_rows(&t).into_iter().flat_map(|(r, row)| xlsx_cells(&t, row).into_iter().map(move |(c, k)| ((r, c), k))).filter_map(|(p, k)| Some((p, f_of(k)?))).collect();
    let Some((_, own)) = cells.iter().find(|x| x.0 == at) else { return Ok(()) };
    if t.inner(*own).is_empty() {
        return Ok(());
    }
    let si = t.attr(*own, "si");
    for (p, _) in cells.iter().filter(|(p, f)| *p != at && t.attr(*f, "si") == si) {
        let f = s.cells.get(p).and_then(|c| c.formula.clone()).filter(|f| !f.is_empty()).ok_or("a formula could not be read")?;
        ch.entry(*p).or_default().formula = Some(f);
    }
    Ok(())
}

/// The list of the cells with formulas, without this one: Excel says a file is damaged when the
/// list names a cell that has none. `None` = nothing is left in it.
pub fn unchain(chain: &str, sheet_id: &str, at: At) -> R<Option<String>> {
    let t = Tree::new(chain)?;
    let (mut e, mut id, mut left) = (Vec::new(), String::new(), 0);
    let name = a1(at.0, at.1);
    let list: Vec<usize> = t.kids(0).collect();
    let mut owed = false;
    for k in list {
        // Without a number the entry belongs to the same sheet as the one before.
        let own = t.attr(k, "i");
        if let Some(i) = &own {
            id = i.clone();
        }
        if id == sheet_id && t.attr(k, "r").as_deref() == Some(&name) {
            e.push(swap(t.els[k].start..t.els[k].end, ""));
            owed |= own.is_some();
            continue;
        }
        left += 1;
        if own.is_none() && owed {
            e.push(swap(t.els[k].start..t.els[k].open, with_attr(t.tag(k), "i", Some(&id))));
        }
        owed = false;
    }
    if left == 0 { Ok(None) } else { apply(chain, e).map(Some) }
}

/// Which cells get a new result. `was` and `now` are what LibreOffice calculated before and after
/// the change. The second list holds cells that it cannot calculate and that may have changed.
pub fn results(file: &[Sheet], was: &[Sheet], now: &[Sheet], target: (usize, At)) -> R<(BTreeMap<usize, Vec<(At, Cell)>>, Vec<(usize, At)>)> {
    let (mut out, mut blind, mut moved) = (BTreeMap::<usize, Vec<(At, Cell)>>::new(), Vec::new(), vec![target]);
    let by_name = |v: &'_ [Sheet], n: &str| v.iter().position(|s| s.name == n).ok_or("a sheet could not be calculated");
    let none = Cell::default();
    let mut unsure = Vec::new();
    for (i, s) in file.iter().enumerate() {
        let (a, b) = (&was[by_name(was, &s.name)?], &now[by_name(now, &s.name)?]);
        for (at, c) in s.cells.iter().filter(|(at, c)| c.formula.is_some() && (i, **at) != target) {
            let (x, y) = (a.cells.get(at).unwrap_or(&none), b.cells.get(at).unwrap_or(&none));
            // Does LibreOffice get what the file says?
            let agrees = c.kind == Kind::Empty || c.same(x);
            if !agrees {
                unsure.push((i, *at, c, !x.same(y)));
            } else if !x.same(y) {
                if y.is_error() && y.value.contains("NAME") && !x.is_error() {
                    return Err("LibreOffice cannot calculate the result".into());
                }
                moved.push((i, *at));
                out.entry(i).or_default().push((*at, y.clone()));
            }
        }
    }
    // The others may use a cell that changed, or one another.
    loop {
        let n = blind.len();
        unsure.retain(|(i, at, c, differs)| {
            let hit = *differs || formula::uses(c.formula.as_deref().unwrap_or(""), &file[*i].name, &|s, rows, cols| moved.iter().any(|(j, m)| file[*j].name.eq_ignore_ascii_case(s) && rows.contains(&m.0) && cols.contains(&m.1)));
            if hit {
                blind.push((*i, *at));
                moved.push((*i, *at));
            }
            !hit
        });
        if blind.len() == n {
            return Ok((out, blind));
        }
    }
}

/// The cells that differ, with their sheet; `Err` when the sheets themselves do.
pub fn differ(a: &[Sheet], b: &[Sheet]) -> R<Vec<(usize, At)>> {
    if a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.name != b.name || a.joined != b.joined || a.locked != b.locked) {
        return Err("the sheets themselves would change".into());
    }
    let mut out = Vec::new();
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        out.extend(a.cells.iter().filter(|(k, c)| b.cells.get(k) != Some(c)).map(|(k, _)| (i, *k)));
        out.extend(b.cells.keys().filter(|k| !a.cells.contains_key(k)).map(|k| (i, *k)));
    }
    Ok(out)
}

// ---------- csv ----------

pub struct Csv {
    pub sign: char,
    /// The fields with their quotes, and the value of each.
    pub rows: Vec<Vec<(Range<usize>, String)>>,
}

/// Every field with its place. The sign between fields is the one that the first line uses.
pub fn read_csv(t: &str) -> Csv {
    let head = t.lines().next().unwrap_or("");
    let sign = [',', ';', '\t'].into_iter().find(|c| head.contains(*c)).unwrap_or(',');
    let (mut rows, mut row, mut start, mut quoted) = (Vec::new(), Vec::new(), if t.starts_with('\u{feff}') { 3 } else { 0 }, false);
    let field = |r: Range<usize>| {
        let raw = &t[r.clone()];
        let v = match raw.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            Some(v) => v.replace("\"\"", "\""),
            None => raw.to_string(),
        };
        (r, v)
    };
    let b = t.as_bytes();
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'"' if quoted || i == start => quoted = !quoted,
            // The second of two quotes inside a field.
            b'"' if b[i - 1] == b'"' && b[start] == b'"' => quoted = true,
            c if c == sign as u8 && !quoted => {
                row.push(field(start..i));
                start = i + 1;
            }
            b'\n' if !quoted => {
                let end = if i > start && b[i - 1] == b'\r' { i - 1 } else { i };
                row.push(field(start..end));
                rows.push(std::mem::take(&mut row));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < b.len() || !row.is_empty() {
        row.push(field(start..b.len()));
        rows.push(row);
    }
    Csv { sign, rows }
}

pub fn set_csv(t: &str, at: At, v: &str) -> R<String> {
    let csv = read_csv(t);
    let quoted = v.contains([csv.sign, '"', '\n', '\r']) || v.starts_with(' ') || v.ends_with(' ');
    let new = if quoted { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() };
    let (r, c) = (at.0 as usize, at.1 as usize);
    let fill = |n: usize| csv.sign.to_string().repeat(n);
    let Some(row) = csv.rows.get(r) else {
        let br = if t.contains("\r\n") { "\r\n" } else { "\n" };
        let first = if t.is_empty() || t.ends_with('\n') { "" } else { br };
        let wide = csv.rows.iter().map(Vec::len).max().unwrap_or(1).max(c + 1);
        // Empty lines before it, as the sheet would show them.
        let gap: String = (csv.rows.len()..r).map(|_| fill(wide - 1) + br).collect();
        return Ok(format!("{t}{first}{gap}{}{new}{}{br}", fill(c), fill(wide - 1 - c)));
    };
    let e = match row.get(c) {
        Some((at, _)) => swap(at.clone(), new),
        None => put(row.last().map_or(0, |x| x.0.end), fill(c + 1 - row.len()) + &new),
    };
    apply(t, vec![e])
}

pub fn csv_sheet(t: &str, name: &str) -> Sheet {
    let mut s = Sheet { name: name.to_string(), ..Sheet::default() };
    for (r, row) in read_csv(t).rows.into_iter().enumerate() {
        for (c, (_, v)) in row.into_iter().enumerate().filter(|x| !x.1.1.is_empty()) {
            s.cells.insert((r as u32, c as u32), Cell { kind: Kind::Text, value: v.clone(), shown: v, ..Cell::default() });
        }
    }
    s
}

/// `B7`, `A1:D10`, `B:B`, `3:5`, also with `Sheet!` before it: sheet, rows, columns.
pub fn range_of(v: &str) -> Option<(Option<String>, Range<u32>, Range<u32>)> {
    let v = v.trim().trim_start_matches('=');
    let (sheet, r) = v.rsplit_once('!').map_or((None, v), |(s, r)| (Some(s.trim_matches('\'').replace("''", "'")), r));
    let (a, b) = r.split_once(':').unwrap_or((r, r));
    let (a, b) = (formula::side(a.trim())?, formula::side(b.trim())?);
    let span = |x: Option<(u32, bool)>, y: Option<(u32, bool)>, max| match (x, y) {
        (Some(x), Some(y)) => Some(x.0.min(y.0)..x.0.max(y.0) + 1),
        (None, None) => Some(0..max),
        _ => None,
    };
    if !r.contains(':') && (a.0.is_none() || a.1.is_none()) {
        return None;
    }
    Some((sheet, span(a.1, b.1, MAX_ROW)?, span(a.0, b.0, MAX_COL)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(at: At, set: New) -> Changes {
        Changes::from([(at, Change { set: Some(set), ..Change::default() })])
    }

    #[test]
    fn values_keep_their_kind() {
        for (v, k) in [("007", "text"), ("7", "number"), ("-3.50", "number"), ("0.5", "number"), ("1.", "text"), ("4,500", "text"), ("1234567890123456", "text"), ("abc", "text"), ("2026-12-24", "text"), ("", "empty"), ("=A1", "formula"), ("1e5", "text"), ("-", "text")] {
            assert_eq!(New::of(v).unwrap().kind(), k, "{v}");
        }
        assert!(New::of("=SUM(").is_err());
    }

    #[test]
    fn an_excel_sheet_changes_in_one_place() {
        let x = |rows: &str| format!("<worksheet><cols><col min=\"3\" max=\"3\" style=\"5\"/></cols><sheetData>{rows}</sheetData><after/></worksheet>");
        let s = x("<row r=\"2\" spans=\"1:2\"><c r=\"A2\" s=\"1\"><v>1</v></c><c r=\"D2\" s=\"2\" t=\"s\"><v>0</v></c></row><row r=\"5\"/>");
        let set = |at, v| set_xlsx(&s, &one(at, New::of(v).unwrap())).unwrap();
        assert_eq!(set((1, 3), "7"), s.replace("<c r=\"D2\" s=\"2\" t=\"s\"><v>0</v></c>", "<c r=\"D2\" s=\"2\"><v>7</v></c>"));
        assert_eq!(set((1, 2), "a & b"), s.replace("<c r=\"D2\"", "<c r=\"C2\" s=\"5\" t=\"inlineStr\"><is><t xml:space=\"preserve\">a &amp; b</t></is></c><c r=\"D2\""));
        assert_eq!(set((4, 0), "=A2*2"), s.replace("<row r=\"5\"/>", "<row r=\"5\"><c r=\"A5\"><f>A2*2</f></c></row>"));
        assert_eq!(set((2, 0), "7"), s.replace("<row r=\"5\"/>", "<row r=\"3\"><c r=\"A3\"><v>7</v></c></row><row r=\"5\"/>"));
        assert_eq!(set((9, 0), "7"), s.replace("<row r=\"5\"/>", "<row r=\"5\"/><row r=\"10\"><c r=\"A10\"><v>7</v></c></row>"));
        assert_eq!(set((1, 0), ""), s.replace("<c r=\"A2\" s=\"1\"><v>1</v></c>", "<c r=\"A2\" s=\"1\"/>"));
        assert_eq!(set_xlsx("<w><sheetData/></w>", &one((0, 0), New::Num("1".into()))).unwrap(), "<w><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></w>");
    }

    #[test]
    fn a_libreoffice_sheet_changes_in_one_place() {
        let s = "<d xmlns:x=\"y\"><office:spreadsheet><table:table table:name=\"S\"><table:table-row table:number-rows-repeated=\"3\"><table:table-cell table:style-name=\"c\" table:number-columns-repeated=\"4\"/></table:table-row><table:table-row><table:table-cell office:value-type=\"float\" office:value=\"1\"><text:p>1</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></d>";
        let new = set_ods(s, &BTreeMap::from([(0, one((1, 2), New::Text("a  b".into())))])).unwrap();
        assert!(new.contains("<table:table-row><table:table-cell table:style-name=\"c\" table:number-columns-repeated=\"4\"/></table:table-row><table:table-row><table:table-cell table:style-name=\"c\" table:number-columns-repeated=\"2\"/><table:table-cell table:style-name=\"c\" office:value-type=\"string\"><text:p>a <text:s/>b</text:p></table:table-cell><table:table-cell table:style-name=\"c\"/></table:table-row><table:table-row>"), "{new}");
        assert_eq!(differ(&read_ods(s).unwrap(), &read_ods(&new).unwrap()).unwrap(), [(0, (1, 2))]);
        let new = set_ods(s, &BTreeMap::from([(0, one((6, 1), New::Num("5".into())))])).unwrap();
        assert_eq!(read_ods(&new).unwrap()[0].cells[&(6, 1)].value, "5");
        assert_eq!(differ(&read_ods(s).unwrap(), &read_ods(&new).unwrap()).unwrap(), [(0, (6, 1))]);
    }

    /// Many cells with the same long text: a small file that would fill the memory.
    #[test]
    fn a_small_file_cannot_fill_the_memory() {
        let long = "x".repeat(1_000_000);
        let rel = |id: &str, kind: &str, to: &str| format!("<Relationship Id=\"{id}\" Type=\"http://x/{kind}\" Target=\"{to}\"/>");
        let excel = |cells: usize| {
            let rows: String = (1..=cells).map(|r| format!("<row r=\"{r}\"><c r=\"A{r}\" t=\"s\"><v>0</v></c></row>")).collect();
            let parts = [
                ("_rels/.rels", format!("<Relationships>{}</Relationships>", rel("a", "officeDocument", "xl/workbook.xml"))),
                ("xl/workbook.xml", "<workbook><sheets><sheet name=\"S\" r:id=\"b\"/></sheets></workbook>".into()),
                ("xl/_rels/workbook.xml.rels", format!("<Relationships>{}{}</Relationships>", rel("b", "worksheet", "s.xml"), rel("c", "sharedStrings", "t.xml"))),
                ("xl/t.xml", format!("<sst><si><t>{long}</t></si></sst>")),
                ("xl/s.xml", format!("<worksheet><sheetData>{rows}</sheetData></worksheet>")),
            ];
            read_xlsx(&parts.into_iter().map(|(n, t)| (n.to_string(), t)).collect())
        };
        assert_eq!(excel(3).unwrap()[0].cells.len(), 3);
        assert_eq!(excel(12_000).unwrap_err(), TOO_MUCH);
        let libre = |n: usize| read_ods(&format!("<d><office:spreadsheet><table:table table:name=\"S\"><table:table-row><table:table-cell table:number-columns-repeated=\"{n}\" office:value-type=\"string\"><text:p>{long}</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></d>"));
        assert_eq!(libre(3).unwrap()[0].cells.len(), 3);
        assert_eq!(libre(12_000).unwrap_err(), TOO_MUCH);
    }

    #[test]
    fn a_csv_changes_in_one_place() {
        let s = "a;b\r\n\"x;\"\"1\"\"\";2\r\n";
        assert_eq!(read_csv(s).rows[1][0].1, "x;\"1\"");
        assert_eq!(set_csv(s, (1, 1), "3;4").unwrap(), "a;b\r\n\"x;\"\"1\"\"\";\"3;4\"\r\n");
        assert_eq!(set_csv(s, (0, 3), "z").unwrap(), "a;b;;z\r\n\"x;\"\"1\"\"\";2\r\n");
        assert_eq!(set_csv(s, (3, 1), "z").unwrap(), format!("{s};\r\n;z\r\n"));
        assert_eq!(set_csv("a,b\n1,2", (2, 0), "3").unwrap(), "a,b\n1,2\n3,\n");
        assert_eq!(read_csv("a,\"b\nc\",\n").rows, [[(0..1, "a".to_string()), (2..7, "b\nc".into()), (8..8, "".into())]]);
    }

    #[test]
    fn the_formula_list_stays_right() {
        let s = "<calcChain><c r=\"A1\" i=\"1\"/><c r=\"A2\"/><c r=\"A1\" i=\"2\"/></calcChain>";
        assert_eq!(unchain(s, "1", (0, 0)).unwrap().unwrap(), "<calcChain><c r=\"A2\" i=\"1\"/><c r=\"A1\" i=\"2\"/></calcChain>");
        assert_eq!(unchain(s, "1", (1, 0)).unwrap().unwrap(), "<calcChain><c r=\"A1\" i=\"1\"/><c r=\"A1\" i=\"2\"/></calcChain>");
        assert_eq!(unchain("<calcChain><c r=\"A1\" i=\"1\"/></calcChain>", "1", (0, 0)).unwrap(), None);
    }

    #[test]
    fn ranges_are_read() {
        assert_eq!(range_of("B7"), Some((None, 6..7, 1..2)));
        assert_eq!(range_of("$A$1:D10"), Some((None, 0..10, 0..4)));
        assert_eq!(range_of("B:C"), Some((None, 0..MAX_ROW, 1..3)));
        assert_eq!(range_of("'My S'!3:5"), Some((Some("My S".into()), 2..5, 0..MAX_COL)));
        for bad in ["", "B", "7", "A0", "A1:B", "x y", "A1:"] {
            assert_eq!(range_of(bad), None, "{bad}");
        }
    }
}
