//! Reading cells, and changing one piece of an office file, a Markdown or a CSV file in its place
//! (D74). The new file is made in memory before the question; writing it is a plain `Op::Write`,
//! so the old version, the undo and the locks are those of every change (`changes.rs`). Before the
//! question the new file is read again: if more than the asked piece differs, nothing happens.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use agentos_core::types::{Data, Ordered, Outcome, Scalar};

use crate::actions::{Actions, Done, MAX_CHARS, MAX_ROWS, arg, blank, err, not_found, plain, record, refused};
use crate::changes::{Op, Plan, bad, failed, full, is_dir, reason, row, there, visible};
use crate::convert::{Changed, Converters, Doc, MAX_DOC};
use crate::docs;
use crate::formula::{MAX_COL, MAX_ROW, a1, col_name};
use crate::guard::{Refused, holds_private_key};
use crate::sheets::{self, At, Cell, Change, Changes, Csv, Kind, New, Parts, Sheet};
use crate::xml::{self, Tree, apply, put, swap, with_attr};

/// Text files that may be edited here.
const MAX_TEXT: u64 = 20_000_000;
/// Formulas and notes that a result of `sheets.get` shows.
const MAX_EXTRA: usize = 10;

/// The new file and what the question says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    pub data: Vec<u8>,
    pub title: &'static str,
    pub rows: Vec<(String, String)>,
    pub texts: Vec<(String, String)>,
    /// For the result: `set B7 to 5`; the name of the file comes after it.
    pub did: String,
    pub note: Option<String>,
}

/// Why an edit is not possible.
#[derive(Debug, Clone, PartialEq)]
pub enum No {
    /// The text or sheet is not there.
    Missing(String),
    Many(String),
    Arg(String),
    Conflict(String),
    Failed(String),
}

impl From<String> for No {
    fn from(s: String) -> No {
        No::Failed(s)
    }
}
impl From<&str> for No {
    fn from(s: &str) -> No {
        No::Failed(s.into())
    }
}
impl No {
    fn done(self) -> Done {
        let e = |code: &str, h: String| plain(err(code, Some(&visible(&h, false))));
        match self {
            No::Missing(h) => e("not_found", h),
            No::Many(h) => e("ambiguous", h),
            No::Arg(h) => e("invalid_arg", h),
            No::Conflict(h) => e("conflict", h),
            No::Failed(h) => failed(&visible(&h, false)),
        }
    }
}

/// The first characters of a text.
pub fn cut(t: &str, n: usize) -> String {
    if t.chars().count() <= n { t.to_string() } else { t.chars().take(n - 1).chain(['…']).collect() }
}

/// Is the file open in LibreOffice or Word? Both put a small file beside it.
fn open_in(p: &Path) -> Option<&'static str> {
    let name = p.file_name()?.to_str()?;
    if there(&p.with_file_name(format!(".~lock.{name}#"))) {
        return Some("LibreOffice");
    }
    // Word leaves out the first letters of a longer name.
    (0..3).filter_map(|n| name.char_indices().nth(n)).any(|(i, _)| there(&p.with_file_name(format!("~${}", &name[i..])))).then_some("Word or Excel")
}

/// Things that an edit would break.
fn closed(data: &[u8], parts: &Parts) -> Result<(), No> {
    let list = xml::zip_list(data)?;
    if list.iter().any(|e| e.name.starts_with("_xmlsignatures/") || e.name == "META-INF/documentsignatures.xml") {
        return Err(No::Conflict("The file has a digital signature, and any change would break it. Tell the user; docs.export can make a copy without it.".into()));
    }
    if parts.get("META-INF/manifest.xml").is_some_and(|m| m.contains("encryption-data")) {
        return Err(No::Failed("it is protected by a password".into()));
    }
    Ok(())
}

impl Actions {
    fn converters(&self) -> Result<&Converters, Done> {
        self.office.as_ref().ok_or_else(|| plain(err("unavailable", Some("The converters are not installed. Tell the user."))))
    }

    /// `sheets.set`, `docs.edit`, `docs.write` and `docs.set`.
    pub fn plan_office(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        let a = |k: &str| arg(args, k).unwrap_or("");
        let p = self.existing(a("file"), "file")?;
        if is_dir(&p) {
            return Err(not_found("file", "files"));
        }
        let doc = Doc::of(&p);
        let sheet = action == "sheets.set";
        let doc = match doc {
            Some(d @ (Doc::Xlsx | Doc::Ods | Doc::Csv)) if sheet => d,
            Some(d @ (Doc::Docx | Doc::Odt | Doc::Markdown)) if !sheet => d,
            Some(Doc::OldText | Doc::OldSheet) => return Err(bad(&format!("This old format cannot be changed. Make a new file of it with docs.export (format {}), then change that one. Tell the user.", if doc == Some(Doc::OldText) { "docx or odt" } else { "xlsx or ods" }))),
            Some(d) if d.is_sheet() => return Err(bad("This is a spreadsheet. Use sheets.set.")),
            Some(Doc::Docx | Doc::Odt | Doc::Markdown) => return Err(bad("This is a document, not a spreadsheet. Use docs.edit.")),
            _ if sheet => return Err(bad("file must be one of: xlsx, ods, csv.")),
            Some(Doc::Pdf) => return Err(bad("A PDF cannot be changed. Tell the user.")),
            _ => return Err(bad("file must be one of: docx, odt, md. For a plain text file use files.edit.")),
        };
        if let Some(program) = open_in(&p) {
            return Err(plain(err("conflict", Some(&format!("The file is open in {program}, which could write over the change. Ask the user to close it there, then try again.")))));
        }
        let (stamp, t) = self.stamped(&p)?;
        if t.bytes > if doc.is_plain() { MAX_TEXT } else { MAX_DOC } {
            return Err(bad("The file is too large to change. Tell the user."));
        }
        let office = self.converters()?;
        // The question and the change after the yes must be about the very same new file.
        let key = format!("{action}\n{}\n{stamp}\n{args:?}", p.display());
        let known = office.last_edit.lock().unwrap_or_else(|p| p.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, e)| e.clone());
        let e = match known {
            Some(e) => e,
            None => {
                let data = fs::read(&p).map_err(|e| failed(&reason(&e)))?;
                let e = match doc {
                    Doc::Csv => set_csv(&data, a("cell"), a("value")),
                    _ if sheet => set_cell(office, doc, &data, a("cell"), a("value"), arg(args, "sheet")),
                    _ => edit_doc(office, doc, &data, action, args),
                }
                .map_err(No::done)?;
                *office.last_edit.lock().unwrap_or_else(|p| p.into_inner()) = Some((key, e.clone()));
                e
            }
        };
        let name = self.shown(&p, false);
        let rows = std::iter::once(row("File", full(&p))).chain(e.rows).collect();
        Ok(Plan { op: Op::Write { path: p.clone(), data: e.data, old: true }, title: e.title.into(), rows, texts: e.texts, seen: vec![(p, stamp)], changed: format!("{} in {name}", e.did), target: name, note: e.note })
    }

    /// `ods` for `x/budget.ods`; `None` when the path does not name a spreadsheet.
    pub fn new_sheet_kind(&self, path: &str) -> Option<String> {
        let e = self.resolve(path).extension()?.to_str()?.to_lowercase();
        matches!(e.as_str(), "ods" | "xlsx" | "csv").then_some(e)
    }

    pub fn plan_new_sheet(&self, path: &str, text: &str) -> Result<Plan, Done> {
        let mut p = self.place(path, "path")?;
        let format = match self.new_sheet_kind(path) {
            Some(f) => f,
            None if p.extension().is_none() && !is_dir(&p) => {
                p = self.place(&format!("{}.ods", self.resolve(path).display()), "path")?;
                "ods".into()
            }
            None => return Err(bad("A new spreadsheet must end with .ods, .xlsx or .csv.")),
        };
        self.free(&p, "path")?;
        let data = if format == "csv" {
            text.as_bytes().to_vec()
        } else {
            let office = self.converters()?;
            let key = format!("new {format}\n{text}");
            let known = office.last_edit.lock().unwrap_or_else(|p| p.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, e)| e.data.clone());
            match known {
                Some(d) => d,
                None => {
                    let data = new_book(office, &format, text).map_err(No::done)?;
                    let e = Edited { data: data.clone(), title: "", rows: vec![], texts: vec![], did: String::new(), note: None };
                    *office.last_edit.lock().unwrap_or_else(|p| p.into_inner()) = Some((key, e));
                    data
                }
            }
        };
        let changed = format!("created {}", self.shown(&p, false));
        let n = sheets::read_csv(text).rows.len();
        let rows = vec![row("New file", full(&p)), row("What", if n == 0 { "an empty spreadsheet".into() } else { format!("a spreadsheet with {n} {}", if n == 1 { "row" } else { "rows" }) })];
        let target = self.shown(&p, false);
        Ok(Plan { op: Op::Write { path: p, data, old: false }, title: "Create a spreadsheet".into(), rows, texts: vec![row("Its cells", text)], seen: vec![], target, changed, note: None })
    }

    // ---------- sheets.get ----------

    pub fn sheets_get(&mut self, args: &[(String, String)]) -> Done {
        match self.cells(args) {
            Ok(d) | Err(d) => d,
        }
    }

    fn cells(&mut self, args: &[(String, String)]) -> Result<Done, Done> {
        let (f, real) = self.guard.open(&self.resolve(arg(args, "file").unwrap_or(""))).map_err(|r| refused(r, "file"))?;
        let m = f.metadata().ok().filter(|m| m.is_file()).ok_or_else(|| not_found("file", "files"))?;
        let doc = match Doc::of(&real) {
            Some(d) if d.is_sheet() => d,
            _ => return Err(bad("This is not a spreadsheet. Read it with files.read.")),
        };
        if m.len() > MAX_DOC {
            return Err(bad("The file is too large to read. Tell the user."));
        }
        let mut data = Vec::new();
        f.take(MAX_DOC).read_to_end(&mut data).map_err(|e| failed(&reason(&e)))?;
        let name = real.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let all = if doc == Doc::Csv {
            Arc::new(vec![sheets::csv_sheet(&String::from_utf8_lossy(&data), &name)])
        } else {
            let office = self.converters()?;
            // Reading page after page of a long sheet opens it only once.
            let key = format!("{}\n{}\n{:?}", real.display(), data.len(), m.modified().ok());
            let known = office.last_sheets.lock().unwrap_or_else(|p| p.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, s)| s.clone());
            match known {
                Some(s) => s,
                None => {
                    let s = office.as_ods(doc, &data).and_then(|c| sheets::read_ods(&c)).map_err(|e| bad(&format!("The file could not be read, because {e}. Tell the user.")))?;
                    let s = Arc::new(s);
                    *office.last_sheets.lock().unwrap_or_else(|p| p.into_inner()) = Some((key, s.clone()));
                    s
                }
            }
        };
        let (in_range, rows, cols) = match arg(args, "range").filter(|r| !r.trim().is_empty()) {
            None => (None, 0..MAX_ROW, 0..MAX_COL),
            Some(r) => sheets::range_of(r).ok_or_else(|| bad("range must look like A1:D10, B7 or B:B."))?,
        };
        let i = find_sheet(&all, arg(args, "sheet").or(in_range.as_deref()), doc == Doc::Csv).map_err(No::done)?;
        let s = &all[i];
        let pick = arg(args, "match").map(str::to_lowercase);
        let mut found: BTreeMap<u32, Vec<(u32, &Cell)>> = BTreeMap::new();
        for ((r, c), x) in s.cells.range((rows.start, 0)..(rows.end, 0)).filter(|((_, c), _)| cols.contains(c)) {
            found.entry(*r).or_default().push((*c, x));
        }
        if let Some(m) = &pick {
            found.retain(|_, v| v.iter().any(|(_, c)| c.shown.to_lowercase().contains(m)));
            if found.is_empty() {
                return Err(plain(err("not_found", Some("No row holds the text in match. Try fewer words, or ask the user."))));
            }
        }
        let secret = |t: &str| holds_private_key(t);
        if s.cells.values().any(|c| secret(&c.shown)) {
            return Err(refused(Refused::Secret, "file"));
        }
        let list: Vec<(u32, Vec<(u32, &Cell)>)> = found.into_iter().collect();
        let say = |(r, v): &(u32, Vec<(u32, &Cell)>)| format!("{}\t{}", r + 1, v.iter().map(|(c, x)| format!("{}={}", col_name(*c), x.shown)).collect::<Vec<_>>().join("\t"));
        let full = record(&list, say, false);
        let more = list.len().saturating_sub(MAX_ROWS);
        let (mut out, mut hidden) = (Vec::new(), false);
        for (r, v) in list.iter().take(MAX_ROWS) {
            let (cells, less) = fit(v);
            hidden |= less;
            let mut o = vec![("row".to_string(), Scalar::Int(*r as i64 + 1))];
            o.extend(cells.into_iter().map(|(c, t)| (col_name(c), Scalar::Text(t))));
            out.push(Ordered(o));
        }
        // What the file says about itself is data, so it is in `text` and not in the hint.
        let mut text = vec![match s.end() {
            Some((r, c)) => format!("Sheet {:?}: cells A1:{} are in use.", cut(&s.name, 40), a1(r, c)),
            None => format!("Sheet {:?} is empty.", cut(&s.name, 40)),
        }];
        if all.len() > 1 {
            let others: Vec<String> = all.iter().enumerate().filter(|(j, _)| *j != i).take(20).map(|(_, s)| format!("{:?}", cut(&s.name, 40))).collect();
            text.push(format!("Other sheets: {}.", others.join(", ")));
        }
        let shown = || list.iter().take(MAX_ROWS).flat_map(|(r, v)| v.iter().map(move |(c, x)| (*r, *c, *x)));
        // Those with an error first: they are what somebody asks about.
        let mut fs: Vec<_> = shown().filter(|x| x.2.formula.is_some()).collect();
        fs.sort_by_key(|x| x.2.kind != Kind::Error);
        if !fs.is_empty() {
            let some: Vec<String> = fs.iter().take(MAX_EXTRA).map(|(r, c, x)| format!("{} ={}", a1(*r, *c), cut(x.formula.as_deref().unwrap_or(""), 100))).collect();
            text.push(format!("Formulas: {}{}", some.join("; "), if fs.len() > MAX_EXTRA { format!("; and {} more", fs.len() - MAX_EXTRA) } else { ".".into() }));
        }
        let notes: Vec<String> = shown().filter_map(|(r, c, x)| Some(format!("{} {:?}", a1(r, c), cut(x.note.as_ref()?, 300)))).take(MAX_EXTRA).collect();
        if !notes.is_empty() {
            text.push(format!("Notes on cells: {}.", notes.join("; ")));
        }
        let hint = hidden.then(|| "Long rows are cut. Ask for fewer columns with range to see all of a cell.".to_string());
        Ok(Done { shown: Outcome { data: Some(Data::Rows(out)), text: Some(visible(&text.join("\n"), true)), more: (more > 0).then_some(more as u32), hint, ..blank(true) }, full, policy: "allow", wish: None, to_claude: None })
    }
}

/// The cells of one row in at most `MAX_CHARS` characters, and whether something was cut.
fn fit(v: &[(u32, &Cell)]) -> (Vec<(u32, String)>, bool) {
    let texts: Vec<(u32, String)> = v.iter().filter(|(_, c)| c.kind != Kind::Empty).map(|(c, x)| (*c, x.shown.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
    // One cell alone may be longer.
    let room = if texts.len() == 1 { MAX_CHARS * 5 } else { MAX_CHARS };
    let len = |cap: usize| texts.iter().map(|t| t.1.chars().count().min(cap) + 4).sum::<usize>();
    let cap = [room, 80, 50, 30, 20, 12].into_iter().find(|c| len(*c) <= room + 4).unwrap_or(12);
    let (mut out, mut used, mut less) = (Vec::new(), 0, false);
    for (c, t) in &texts {
        let s = cut(t, cap);
        used += s.chars().count() + 4;
        if used > room + 4 {
            return (out, true);
        }
        less |= s != *t;
        out.push((*c, s));
    }
    (out, less)
}

/// The number of the sheet with this name; without a name the first one.
fn find_sheet(all: &[Sheet], name: Option<&str>, csv: bool) -> Result<usize, No> {
    let Some(n) = name.filter(|n| !n.trim().is_empty()) else { return if all.is_empty() { Err("it has no sheets".into()) } else { Ok(0) } };
    let same = |s: &Sheet| s.name.trim().to_lowercase() == n.trim().to_lowercase();
    all.iter().position(same).ok_or_else(|| match csv {
        true => No::Missing("A CSV file has only one sheet. Leave out sheet.".into()),
        false => No::Missing(format!("There is no sheet with this name. The sheets are: {}. Use one of them, or ask the user.", all.iter().take(20).map(|s| format!("{:?}", cut(&s.name, 40))).collect::<Vec<_>>().join(", "))),
    })
}

/// `B7`, also as `Sheet!B7`.
fn target(cell: &str) -> Result<(Option<String>, At), No> {
    match sheets::range_of(cell) {
        Some((s, r, c)) if r.len() == 1 && c.len() == 1 => Ok((s, (r.start, c.start))),
        _ => Err(No::Arg("cell must be one cell, for example B7.".into())),
    }
}

fn new_value(v: &str) -> Result<New, No> {
    if xml::unfit(v) || v.chars().count() > 32_000 {
        return Err(No::Arg("value holds signs that a cell cannot hold, or it is too long.".into()));
    }
    New::of(v).map_err(|e| No::Arg(format!("The formula in value is not right: {e}. Correct it, or ask the user.")))
}

fn set_csv(data: &[u8], cell: &str, value: &str) -> Result<Edited, No> {
    let t = std::str::from_utf8(data).map_err(|_| No::Arg("The file is not written in UTF-8, so it cannot be changed safely. Tell the user.".into()))?;
    let at = target(cell)?.1;
    if matches!(new_value(value)?, New::Formula(_)) {
        return Err(No::Arg("A CSV file holds only values, no formulas. Write the result, or use docs.export to make an ods or xlsx file of it.".into()));
    }
    let Csv { rows, .. } = sheets::read_csv(t);
    if at.0 as usize > rows.len() + 1000 || at.1 > 1000 {
        return Err(No::Arg("cell is far outside of the data. Use one near it.".into()));
    }
    let new = sheets::set_csv(t, at, value)?;
    let (a, b) = (sheets::csv_sheet(t, ""), sheets::csv_sheet(&new, ""));
    let old = a.cells.get(&at).map(|c| c.value.clone()).unwrap_or_default();
    if old == value {
        return Err(No::Arg("The cell already holds this value. Nothing was changed.".into()));
    }
    if sheets::differ(&[a], std::slice::from_ref(&b))? != [(0, at)] || b.cells.get(&at).map_or("", |c| c.value.as_str()) != value {
        return Err("more than this cell would change".into());
    }
    let name = a1(at.0, at.1);
    Ok(Edited { data: new.into(), title: "Change a cell", rows: vec![row("Cell", name.clone())], texts: vec![row("Old value", empty(&old)), row("New value", empty(value))], did: format!("set {name} to {}", empty(&cut(value, 80))), note: None })
}

fn empty(v: &str) -> String {
    if v.is_empty() { "(empty)".into() } else { v.into() }
}

/// All sheets as they are in the file.
fn book(doc: Doc, parts: &Parts) -> Result<Vec<Sheet>, String> {
    if doc == Doc::Ods { sheets::read_ods(parts.get("content.xml").ok_or("it is damaged, or not what its name says")?) } else { sheets::read_xlsx(parts) }
}

/// The parts with these changes in the sheets.
fn with(doc: Doc, parts: &Parts, all: &BTreeMap<usize, Changes>) -> Result<Changed, String> {
    if doc == Doc::Ods {
        return Ok(vec![("content.xml".into(), sheets::set_ods(&parts["content.xml"], all)?)]);
    }
    let names = sheets::sheet_parts(parts)?;
    all.iter().map(|(i, ch)| Ok((names[*i].1.clone(), sheets::set_xlsx(&parts[&names[*i].1], ch)?))).collect()
}

/// All parts with formulas, `ch` in place of the old ones, without the stored results.
fn bare(doc: Doc, parts: &Parts, ch: &Changed) -> Result<Changed, String> {
    let names: Vec<String> = if doc == Doc::Ods { vec!["content.xml".into()] } else { sheets::sheet_parts(parts)?.into_iter().map(|s| s.1).collect() };
    names
        .into_iter()
        .map(|n| {
            let t = ch.iter().find(|c| c.0 == n).map_or(parts.get(&n), |c| Some(&c.1)).ok_or("a sheet is missing")?;
            Ok((n, if doc == Doc::Ods { sheets::bare_ods(t)? } else { sheets::bare_xlsx(t)? }))
        })
        .collect()
}

fn set_cell(office: &Converters, doc: Doc, data: &[u8], cell: &str, value: &str, sheet: Option<&str>) -> Result<Edited, No> {
    let (in_cell, at) = target(cell)?;
    let new = new_value(value)?;
    let parts = office.unpack(data)?;
    closed(data, &parts)?;
    let file = book(doc, &parts)?;
    let i = find_sheet(&file, sheet.or(in_cell.as_deref()), false)?;
    let s = &file[i];
    let name = a1(at.0, at.1);
    if s.locked {
        return Err(No::Conflict("The sheet is protected against changes. Ask the user to take the protection off first.".into()));
    }
    for (rows, cols, formula) in s.joined.iter().filter(|(r, c, _)| r.contains(&at.0) && c.contains(&at.1)) {
        let first = a1(rows.start, cols.start);
        if *formula {
            return Err(No::Arg(format!("{name} is part of a formula that fills several cells from {first}. It cannot be changed here. Tell the user.")));
        }
        if at != (rows.start, cols.start) {
            return Err(No::Arg(format!("{name} is part of a merged cell. Only its first cell {first} can be set.")));
        }
    }
    if doc == Doc::Xlsx && heads_table(&parts, i, at)? {
        return Err(No::Arg(format!("{name} is a column name of a table that formulas use. It cannot be changed here. Tell the user.")));
    }
    let none = Cell::default();
    let old = s.cells.get(&at).unwrap_or(&none);
    let same = match &new {
        New::Formula(f) => old.formula.as_ref() == Some(f),
        New::Empty => old.kind == Kind::Empty && old.formula.is_none(),
        New::Num(v) => old.formula.is_none() && old.kind == Kind::Num && old.value == *v,
        New::Text(v) => old.formula.is_none() && old.kind == Kind::Text && old.value == *v,
    };
    if same {
        return Err(No::Arg(format!("{name} already holds this. Nothing was changed.")));
    }
    let mut all: BTreeMap<usize, Changes> = BTreeMap::from([(i, Changes::from([(at, Change { set: Some(new.clone()), ..Change::default() })]))]);
    if doc == Doc::Xlsx {
        let part = &sheets::sheet_parts(&parts)?[i].1;
        sheets::free_shared(&parts[part], s, at, all.get_mut(&i).ok_or("no sheet")?)?;
    }
    let is_formula = matches!(new, New::Formula(_));
    let formulas = is_formula || file.iter().any(|s| s.cells.values().any(|c| c.formula.is_some()));
    let (mut more, mut blind) = (Vec::new(), Vec::new());
    let (mut was_shown, mut now_shown) = (old.shown.clone(), String::new());
    let visible_in = |v: &[Sheet], j: usize, p: At| v.iter().find(|x| x.name == file[j].name).and_then(|x| x.cells.get(&p)).map(|c| c.shown.clone()).unwrap_or_default();
    if formulas || matches!(new, New::Num(_)) || old.kind == Kind::Num {
        let set = with(doc, &parts, &all)?;
        let made = office.calculate(doc.ext(), data, &[bare(doc, &parts, &vec![])?, bare(doc, &parts, &set)?])?;
        let look = |n: usize| -> Result<Vec<Sheet>, String> { sheets::read_ods(made[n].0.get("content.xml").ok_or("LibreOffice could not open it")?) };
        let seen = [look(0)?, look(1)?];
        let of = |v: &[Sheet]| v.iter().find(|x| x.name == s.name).and_then(|x| x.cells.get(&at)).cloned().unwrap_or_default();
        let result = of(&seen[1]);
        (was_shown, now_shown) = (of(&seen[0]).shown, result.shown.clone());
        if is_formula && ["Err:", "#NAME?", "#REF!"].iter().any(|e| result.shown.starts_with(e)) {
            let why = match result.shown.as_str() {
                "#NAME?" => "it uses a name or a function that does not exist".to_string(),
                "#REF!" => "it uses a sheet or a cell that does not exist".into(),
                "Err:522" | "Err:523" => "it uses its own result".into(),
                e => format!("LibreOffice cannot read it ({e})"),
            };
            return Err(No::Arg(format!("The formula in value is not right: {why}. Correct it, or ask the user.")));
        }
        let raw = if doc == Doc::Ods { seen.clone() } else { [sheets::read_xlsx(&made[0].1)?, sheets::read_xlsx(&made[1].1)?] };
        if is_formula || (doc == Doc::Ods && matches!(new, New::Num(_))) {
            all.entry(i).or_default().entry(at).or_default().result = Some(Some(of(&raw[1])));
        }
        let (res, b) = sheets::results(&file, &raw[0], &raw[1], (i, at))?;
        for (j, v) in res {
            for (p, c) in v {
                let (before, after) = (visible_in(&seen[0], j, p), visible_in(&seen[1], j, p));
                let place = if j == i { a1(p.0, p.1) } else { format!("{}!{}", cut(&file[j].name, 40), a1(p.0, p.1)) };
                more.push(format!("{place}: {} → {}", empty(&cut(&before, 40)), empty(&cut(&after, 40))));
                all.entry(j).or_default().entry(p).or_default().result = Some(Some(c));
            }
        }
        for (j, p) in &b {
            all.entry(*j).or_default().entry(*p).or_default().result = Some(None);
        }
        blind = b;
    }
    let mut changed = with(doc, &parts, &all)?;
    let mut gone = Vec::new();
    if doc == Doc::Xlsx {
        if old.formula.is_some() && !is_formula {
            gone = drop_from_chain(&parts, i, at, &mut changed)?;
        }
        if !blind.is_empty() {
            let main = sheets::main_part(&parts)?;
            let t = changed.iter().find(|c| c.0 == main).map_or(parts[&main].clone(), |c| c.1.clone());
            changed.retain(|c| c.0 != main);
            changed.push((main, calculate_on_load(&t)?));
        }
    }
    let out = office.pack(data, &changed, &gone.iter().map(String::as_str).collect::<Vec<_>>())?;

    // Look at the new file as it is: only what was asked may differ.
    let after = office.unpack(&out)?;
    let now = book(doc, &after)?;
    let may: std::collections::HashSet<(usize, At)> = all.iter().flat_map(|(j, c)| c.keys().map(move |p| (*j, *p))).collect();
    let more_differs = sheets::differ(&file, &now)?.iter().any(|x| !may.contains(x));
    let kept = all.iter().flat_map(|(j, c)| c.keys().map(move |p| (*j, *p))).filter(|x| *x != (i, at)).all(|(j, p)| match (file[j].cells.get(&p), now[j].cells.get(&p)) {
        (Some(a), Some(b)) => a.formula == b.formula && a.looks_like(b),
        _ => false,
    });
    let got = now[i].cells.get(&at).unwrap_or(&none);
    let right = match &new {
        New::Empty => got.kind == Kind::Empty && got.formula.is_none(),
        New::Num(v) => got.kind == Kind::Num && got.value == *v && got.formula.is_none(),
        New::Text(v) => got.kind == Kind::Text && got.shown.replace('\r', "") == v.replace('\r', "") && got.formula.is_none(),
        New::Formula(f) => got.formula.as_deref().is_some_and(|g| crate::formula::plain(g) == crate::formula::plain(f)),
    };
    let (mut a, mut b) = (Converters::shape_of(doc, &parts).counts, Converters::shape_of(doc, &after).counts);
    (a.cells, a.formulas, b.cells, b.formulas) = (0, 0, 0, 0);
    if more_differs || !kept || !right || (old.kind != Kind::Empty && !old.looks_like(got) && got.kind != Kind::Empty) || a != b {
        return Err("more than this cell would change".into());
    }

    let say = |c: &Cell, shown: &str| match &c.formula {
        Some(f) => format!("={}  (result: {})", crate::formula::plain(f), empty(shown)),
        None if c.kind == Kind::Num && !shown.is_empty() && shown != c.value => format!("{}  (shown as {shown})", c.value),
        None => empty(&c.value),
    };
    let mut rows = vec![row("Sheet", visible(&s.name, false)), row("Cell", format!("{name}, as {}", new.kind()))];
    let count = more.len();
    if count > 0 {
        more.truncate(8);
        if count > 8 {
            more.push(format!("and {} more", count - 8));
        }
        rows.push(row("New results", visible(&more.join("\n"), true)));
    }
    let mut note = None;
    if !blind.is_empty() {
        let list = blind.iter().take(5).map(|(j, p)| if *j == i { a1(p.0, p.1) } else { format!("{}!{}", cut(&file[*j].name, 40), a1(p.0, p.1)) }).collect::<Vec<_>>().join(", ");
        let w = format!("{} cells hold formulas that cannot be calculated here ({}{}). Their old results are taken out; Excel calculates them when it opens the file.", blind.len(), visible(&list, false), if blind.len() > 5 { ", …" } else { "" });
        rows.push(row("Take care", w.clone()));
        note = Some(format!("Tell the user: {w}"));
    }
    let shown_new = New::Formula(String::new()).kind() == new.kind();
    let did = format!("set {name} on sheet {} to {}{}", visible(&cut(&s.name, 40), false), empty(&visible(&cut(value, 80), false)), if shown_new { format!(" (result: {})", empty(&visible(&cut(&now_shown, 40), false))) } else { String::new() });
    let fresh = Cell { shown: String::new(), value: value.to_string(), ..got.clone() };
    Ok(Edited { data: out, title: "Change a cell", rows, texts: vec![row("Old value", say(old, &was_shown)), row("New value", say(&fresh, &now_shown))], did, note })
}

/// Is the cell in the header row of an Excel table? Its text must be the same as in the table's own part.
fn heads_table(parts: &Parts, sheet: usize, at: At) -> Result<bool, String> {
    let part = &sheets::sheet_parts(parts)?[sheet].1;
    for (_, p) in sheets::rels(parts, part).into_values().filter(|r| r.0 == "table") {
        let Some(t) = parts.get(&p) else { continue };
        let t = Tree::new(t)?;
        if let Some((_, r, c)) = t.attr(0, "ref").and_then(|r| sheets::range_of(&r))
            && t.attr(0, "headerRowCount").as_deref() != Some("0")
            && r.start == at.0
            && c.contains(&at.1)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Takes the cell out of the list of formulas; gives back the part that goes when nothing is left.
fn drop_from_chain(parts: &Parts, sheet: usize, at: At, changed: &mut Changed) -> Result<Vec<String>, String> {
    let main = sheets::main_part(parts)?;
    let rel = sheets::rels(parts, &main);
    let Some((id, chain)) = rel.iter().find(|r| r.1.0 == "calcChain").map(|r| (r.0.clone(), r.1.1.clone())).filter(|r| parts.contains_key(&r.1)) else { return Ok(vec![]) };
    let part = &sheets::sheet_parts(parts)?[sheet].1;
    let t = Tree::new(&parts[&main])?;
    let list = t.kid(0, "sheets").ok_or("it has no sheets")?;
    let sheet_id = t.kids(list).find(|k| t.attr(*k, "r:id").and_then(|r| rel.get(&r)).is_some_and(|r| r.1 == *part)).and_then(|k| t.attr(k, "sheetId")).ok_or("a sheet has no number")?;
    if let Some(new) = sheets::unchain(&parts[&chain], &sheet_id, at)? {
        if new != parts[&chain] {
            changed.push((chain, new));
        }
        return Ok(vec![]);
    }
    let (folder, name) = main.rsplit_once('/').unwrap_or(("", &main));
    for (p, key, value) in [("[Content_Types].xml".to_string(), "PartName", format!("/{chain}")), (format!("{folder}/_rels/{name}.rels"), "Id", id)] {
        let s = parts.get(&p).ok_or("a part is missing")?;
        let t = Tree::new(s)?;
        let e = t.kids(0).filter(|k| t.attr(*k, key).as_deref() == Some(&value)).map(|k| swap(t.els[k].start..t.els[k].end, "")).collect();
        changed.push((p, apply(s, e)?));
    }
    Ok(vec![chain])
}

fn calculate_on_load(workbook: &str) -> Result<String, String> {
    let t = Tree::new(workbook)?;
    let e = match t.kid(0, "calcPr") {
        Some(k) => swap(t.els[k].start..t.els[k].open, with_attr(t.tag(k), "fullCalcOnLoad", Some("1"))),
        None => {
            let after = ["definedNames", "externalReferences", "functionGroups", "sheets"].iter().find_map(|n| t.kid(0, n)).ok_or("it has no sheets")?;
            put(t.els[after].end, "<calcPr fullCalcOnLoad=\"1\"/>")
        }
    };
    apply(workbook, vec![e])
}

/// A new spreadsheet from CSV text. Fields that start with `=` become formulas.
fn new_book(office: &Converters, format: &str, text: &str) -> Result<Vec<u8>, No> {
    if xml::unfit(text) {
        return Err(No::Arg("text holds signs that a cell cannot hold.".into()));
    }
    let csv = sheets::read_csv(text);
    let quote = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
    let mut plain = String::new();
    let mut ch = Changes::new();
    for (r, row) in csv.rows.iter().enumerate() {
        for (c, (_, v)) in row.iter().enumerate() {
            let v = v.trim();
            let v = if v.starts_with('=') {
                let New::Formula(f) = new_value(v).map_err(|e| match e {
                    No::Arg(h) => No::Arg(h.replace("in value", &format!("for {}", a1(r as u32, c as u32)))),
                    e => e,
                })? else {
                    continue;
                };
                ch.insert((r as u32, c as u32), Change { set: Some(New::Formula(f)), ..Change::default() });
                ""
            } else {
                v
            };
            plain += &format!("{}{}", if c > 0 { "," } else { "" }, if v.is_empty() { String::new() } else { quote(v) });
        }
        plain.push('\n');
    }
    let made = office.new_sheet(&format!("new {format}\n{plain}"), plain.as_bytes(), format)?;
    if !made.lost.is_empty() {
        return Err(No::Failed(format!("the new file would miss {}", made.lost.join("; "))));
    }
    if ch.is_empty() {
        return Ok(made.data);
    }
    let doc = if format == "ods" { Doc::Ods } else { Doc::Xlsx };
    let parts = office.unpack(&made.data)?;
    let mut all = BTreeMap::from([(0, ch)]);
    let set = with(doc, &parts, &all)?;
    let made_now = office.calculate(format, &made.data, &[set])?.pop().ok_or("nothing came out")?;
    let seen = sheets::read_ods(made_now.0.get("content.xml").ok_or("LibreOffice could not open it")?)?;
    let raw = if doc == Doc::Ods { seen.clone() } else { sheets::read_xlsx(&made_now.1)? };
    for (at, x) in all.get_mut(&0).ok_or("no sheet")?.iter_mut() {
        let shown = seen[0].cells.get(at).map(|c| c.shown.clone()).unwrap_or_default();
        if ["Err:", "#NAME?", "#REF!"].iter().any(|e| shown.starts_with(e)) {
            return Err(No::Arg(format!("The formula for {} is not right ({shown}). Correct it, or ask the user.", a1(at.0, at.1))));
        }
        x.result = Some(raw[0].cells.get(at).cloned());
    }
    Ok(office.pack(&made.data, &with(doc, &parts, &all)?, &[])?)
}

fn edit_doc(office: &Converters, doc: Doc, data: &[u8], action: &str, args: &[(String, String)]) -> Result<Edited, No> {
    let a = |k: &str| arg(args, k).unwrap_or("");
    if ["find", "replace", "text", "after"].iter().any(|k| xml::unfit(a(k))) {
        return Err(No::Arg("The text holds signs that a document cannot hold.".into()));
    }
    let what = match action {
        "docs.edit" => docs::What::Edit { find: a("find"), new: a("replace") },
        "docs.write" => docs::What::Write { text: a("text"), after: arg(args, "after").filter(|t| !t.trim().is_empty()) },
        _ => docs::What::Set { find: a("find"), style: a("style") },
    };
    if doc == Doc::Markdown {
        let t = std::str::from_utf8(data).map_err(|_| No::Arg("The file is not written in UTF-8, so it cannot be changed safely. Tell the user.".into()))?;
        return docs::markdown(t, &what);
    }
    let parts = office.unpack(data)?;
    closed(data, &parts)?;
    let (changed, mut e) = docs::office(doc, &parts, &what)?;
    e.data = office.pack(data, &changed, &[])?;
    docs::check(doc, &parts, &office.unpack(&e.data)?, &what, &e)?;
    Ok(e)
}
