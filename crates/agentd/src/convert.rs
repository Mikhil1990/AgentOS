//! Office files and PDF: reading them as text, and exporting to other formats (D71). Pandoc,
//! LibreOffice, Typst and pdftotext are separate programs in a folder of their own, a small system
//! that `scripts/build-converters.sh` makes. They run in a sandbox: no network, nothing of the
//! home folder, only a copy of the files they need, with limits for time and size. What they
//! bring back is compared with the original (`shape.rs`).

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::changes::{Temp, new_file, tool};
use crate::shape::{self, Counts, Need, Shape};
use crate::sheets::{self, Parts};
use crate::xml;

pub const MAX_DOC: u64 = 50_000_000;
/// Of all results of one run together.
const MAX_RESULT: u64 = 200_000_000;
const SECONDS: &str = "120";
/// A character of the private range, for `shape::mark_heads` and `read.lua`.
const MARK: char = '\u{e0a7}';
const READ_LUA: &str = include_str!("read.lua");
const COUNT_LUA: &str = include_str!("count.lua");
const PICTURES_LUA: &str = include_str!("pictures.lua");
/// LibreOffice starts from nothing each time, so no setting of an earlier file is left.
const OFFICE: &str = "office() { soffice -env:UserInstallation=file:///tmp/lo --headless --norestore --convert-to \"$1\" --outdir \"$2\" \"$3\" >&2 && [ -n \"$(ls -A \"$2\")\" ]; }\n";
const XML: &str = "parts() { mkdir -p /tmp/x \"$2\" && unzip -q -o \"$1\" '*.xml' -d /tmp/x >&2; for f in /tmp/x/word/*.xml /tmp/x/xl/*.xml /tmp/x/xl/worksheets/*.xml /tmp/x/xl/charts/*.xml /tmp/x/content.xml /tmp/x/styles.xml; do [ -f \"$f\" ] && cp \"$f\" \"$2/\"; done; rm -rf /tmp/x; [ -n \"$(ls -A \"$2\")\" ]; }\n";

/// All XML of a file, also in folders: a `/` in a name becomes `%`.
const FLAT: &str = "flat() { rm -rf /tmp/x; mkdir -p /tmp/x \"$2\"; unzip -q -o \"$1\" '*.xml' '*.rels' -d /tmp/x >&2 || [ $? = 11 ]; (cd /tmp/x && find . -type f -print0 | while IFS= read -r -d '' f; do n=${f#./}; case $n in *%*) ;; *.xml|*.rels) cp \"$f\" \"$2/${n//\\//%}\";; esac; done); rm -rf /tmp/x; }\n";
/// Puts the files of folder `$2` into the zip `$1`. The time is fixed: the same change gives the same bytes.
const PACK: &str = "put() { (cd \"$2\" && find . -type f -exec touch -d '1990-01-01 00:00:00' {} + && find . -type f | sed 's|^\\./||' | sort | TZ=UTC zip -q -X \"$1\" -@ >&2); }\n";

type Files = Vec<(String, Vec<u8>)>;
/// Parts of an office file that get a new text.
pub type Changed = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Doc {
    Markdown,
    Docx,
    Odt,
    Xlsx,
    Ods,
    Csv,
    Pdf,
    /// The old formats of Word and Excel, and RTF: turned into the new ones first.
    OldText,
    OldSheet,
}

impl Doc {
    pub fn of(p: &Path) -> Option<Doc> {
        Some(match p.extension()?.to_str()?.to_lowercase().as_str() {
            "md" | "markdown" => Doc::Markdown,
            "docx" | "docm" => Doc::Docx,
            "odt" => Doc::Odt,
            "xlsx" | "xlsm" => Doc::Xlsx,
            "ods" => Doc::Ods,
            "csv" => Doc::Csv,
            "pdf" => Doc::Pdf,
            "doc" | "rtf" => Doc::OldText,
            "xls" => Doc::OldSheet,
            _ => return None,
        })
    }

    /// The name it has in the sandbox; macros never matter there.
    pub fn ext(self) -> &'static str {
        match self {
            Doc::Markdown => "md",
            Doc::Docx => "docx",
            Doc::Odt => "odt",
            Doc::Xlsx => "xlsx",
            Doc::Ods => "ods",
            Doc::Csv => "csv",
            Doc::Pdf => "pdf",
            Doc::OldText => "doc",
            Doc::OldSheet => "xls",
        }
    }

    pub fn is_sheet(self) -> bool {
        matches!(self, Doc::Xlsx | Doc::Ods | Doc::Csv | Doc::OldSheet)
    }

    /// Text that `files.read` shows as it is.
    pub fn is_plain(self) -> bool {
        matches!(self, Doc::Markdown | Doc::Csv)
    }

    /// What `docs.export` can make of it.
    pub fn targets(self) -> &'static [&'static str] {
        match self {
            Doc::Markdown | Doc::OldText => &["pdf", "docx", "odt", "txt"],
            Doc::Docx => &["pdf", "odt", "txt"],
            Doc::Odt => &["pdf", "docx", "txt"],
            Doc::Xlsx => &["pdf", "ods"],
            Doc::Ods => &["pdf", "xlsx"],
            Doc::Csv | Doc::OldSheet => &["pdf", "xlsx", "ods"],
            Doc::Pdf => &["txt"],
        }
    }
}

/// A new file or text, and what is in the original but not in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub data: Vec<u8>,
    pub lost: Vec<String>,
    /// What to say when nothing was lost: how far the check goes.
    pub check: &'static str,
    /// Something in it that the user may not expect.
    pub warn: Option<&'static str>,
}

const EDITS: &str = "The document has recorded changes. The PDF shows them, also the deleted text. To avoid that, first accept or reject the changes in LibreOffice.";

const FULL: &str = "Nothing is missing. Compared: headings, lists, tables with their header rows, links, pictures, footnotes and all words.";
const FULL_SHEET: &str = "Nothing is missing. Compared: sheets, filled cells, formulas and all text.";
const WORDS: &str = "No words are missing. Not compared: the look, pictures and tables.";
/// Nothing was compared.
const NONE: &str = "";

pub struct Converters {
    root: PathBuf,
    /// The last export. The question and the change after the yes must show and write the same file.
    last: Mutex<Option<(String, Made)>>,
    /// The same for the last edit, and the last spreadsheet that was read.
    pub last_edit: Mutex<Option<(String, crate::edits::Edited)>>,
    pub last_sheets: Mutex<Option<(String, std::sync::Arc<Vec<crate::sheets::Sheet>>)>>,
}

fn said(files: &Files, name: &str) -> String {
    files.iter().find(|(n, _)| n == name).map(|(_, b)| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

/// The results in one folder, without the folder's name.
fn inside(files: &Files, folder: &str) -> Files {
    files.iter().filter_map(|(n, b)| Some((n.strip_prefix(folder)?.strip_prefix('/')?.to_string(), b.clone()))).collect()
}

/// The results of `flat` in one folder.
fn parts_in(files: &Files, folder: &str) -> Parts {
    inside(files, folder).into_iter().filter_map(|(n, b)| Some((n.replace('%', "/"), String::from_utf8(b).ok()?))).collect()
}

impl Converters {
    pub fn new(root: PathBuf) -> Result<Converters, String> {
        for p in [root.join("usr/bin/pandoc"), root.join("usr/bin/soffice"), root.join("usr/bin/typst"), "/usr/bin/bwrap".into()] {
            // A link inside the folder can point to a place that is only there in the sandbox.
            fs::symlink_metadata(&p).map_err(|_| format!("{} is missing", p.display()))?;
        }
        Ok(Converters { root, last: Mutex::new(None), last_edit: Mutex::new(None), last_sheets: Mutex::new(None) })
    }

    #[cfg(test)]
    pub fn try_run(&self, files: &[(&str, &[u8])], script: &str) -> Result<Files, String> {
        self.run(files, script)
    }

    /// Runs `script` with `files` in `/tmp/in`; gives back what it leaves in `/tmp/out`.
    fn run(&self, files: &[(&str, &[u8])], script: &str) -> Result<Files, String> {
        let work = Temp::new(&std::env::temp_dir());
        let make = |p: &Path| fs::DirBuilder::new().recursive(true).mode(0o700).create(p).map_err(|e| format!("no room to convert: {e}"));
        let (input, out) = (work.0.join("in"), work.0.join("out"));
        make(&input)?;
        make(&out)?;
        for (name, data) in files {
            let p = input.join(name);
            if Path::new(name).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
                return Err("a file name that cannot be used".into());
            }
            make(p.parent().unwrap_or(&input))?;
            std::io::Write::write_all(&mut new_file(&p, 0o600)?, data).map_err(|e| format!("no room to convert: {e}"))?;
        }
        let s = |p: &Path| p.to_string_lossy().into_owned();
        let (root, input, out_dir) = (s(&self.root), s(&input), s(&out));
        let script = format!("mkdir -p /tmp/h; cp -r /tmp/in /tmp/w; cd /tmp/w\n{OFFICE}{XML}{FLAT}{PACK}{script}");
        #[rustfmt::skip]
        let args = [
            "-k", "5", SECONDS, "prlimit", "--as=8000000000", "--fsize=200000000", "--core=0", "--",
            "bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--cap-drop", "ALL",
            "--setenv", "PATH", "/usr/bin", "--setenv", "HOME", "/tmp/h", "--setenv", "LC_ALL", "C.UTF-8", "--setenv", "SOURCE_DATE_EPOCH", "0",
            "--ro-bind", &root, "/", "--proc", "/proc", "--dev", "/dev", "--size", "1000000000", "--tmpfs", "/tmp",
            "--ro-bind", &input, "/tmp/in", "--bind", &out_dir, "/tmp/out", "--chdir", "/tmp/in",
            "/usr/bin/bash", "-c", &script,
        ];
        let (code, _said) = tool("timeout", &args, Path::new("/"), None, None)?;
        #[cfg(test)]
        if code != 0 {
            eprintln!("converter: {code}: {}", _said.chars().take(600).collect::<String>());
        }
        match code {
            0 => {}
            124 | 137 => return Err("it took too long".into()),
            _ => return Err("the file is damaged, protected by a password, or not what its name says".into()),
        }
        // The converters read files of strangers, so what they leave is not trusted: only normal
        // files, one level of folders, and a limit for the size.
        let (mut got, mut left) = (Files::new(), MAX_RESULT);
        let mut todo = vec![(out, String::new())];
        while let Some((d, prefix)) = todo.pop() {
            for e in fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
                let name = format!("{prefix}{}", e.file_name().to_string_lossy());
                let kind = e.file_type().map_err(|e| e.to_string())?;
                if kind.is_dir() && prefix.is_empty() {
                    todo.push((e.path(), format!("{name}/")));
                } else if kind.is_file() {
                    let f = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(e.path()).map_err(|e| e.to_string())?;
                    let mut b = Vec::new();
                    f.take(left + 1).read_to_end(&mut b).map_err(|e| e.to_string())?;
                    left = left.checked_sub(b.len() as u64).ok_or("the result is too large")?;
                    got.push((name, b));
                }
            }
        }
        got.sort();
        Ok(got)
    }

    pub fn shape_of(d: Doc, parts: &Parts) -> Shape {
        // `shape.rs` knows the parts by their last name.
        let files: Files = parts.iter().filter(|(n, _)| !["_rels", "docProps", "theme", "glossary", "customXml", "META-INF"].iter().any(|f| n.contains(f))).map(|(n, t)| (n.rsplit('/').next().unwrap_or(n).to_string(), t.clone().into_bytes())).collect();
        Self::shape(d, &files)
    }

    fn shape(d: Doc, parts: &Files) -> Shape {
        match d {
            Doc::Docx => shape::of_docx(parts),
            Doc::Odt => shape::of_odt(parts),
            Doc::Xlsx => shape::of_xlsx(parts),
            Doc::Ods => shape::of_ods(parts),
            _ => Shape::default(),
        }
    }

    /// A document as Markdown, a spreadsheet as rows, a PDF as its text.
    pub fn read(&self, d: Doc, data: &[u8]) -> Result<Made, String> {
        match d {
            Doc::Pdf => {
                let r = self.run(&[("f.pdf", data)], "pdftotext -layout -enc UTF-8 f.pdf /tmp/out/t")?;
                let t = said(&r, "t").replace('\u{c}', "\n");
                if !t.chars().any(char::is_alphanumeric) {
                    return Err("it holds no text, only pictures of pages".into());
                }
                Ok(Made { data: squeeze(&t).into(), lost: vec![], check: NONE, warn: None })
            }
            Doc::OldText | Doc::OldSheet => {
                let (new, ext) = if d == Doc::OldText { (Doc::Docx, "docx") } else { (Doc::Xlsx, "xlsx") };
                Ok(Made { check: NONE, ..self.read(new, &self.renew(d, ext, data)?)? })
            }
            Doc::Docx | Doc::Odt => {
                let name = format!("f.{}", d.ext());
                let parts = inside(&self.run(&[(&name, data)], &format!("parts {name} /tmp/out/p"))?, "p");
                let old = Self::shape(d, &parts);
                // The table headers of LibreOffice files need help.
                let marked = if d == Doc::Odt { shape::mark_heads(&said(&parts, "content.xml"), MARK) } else { String::new() };
                let mut files: Vec<(&str, &[u8])> = vec![(&name, data), ("read.lua", READ_LUA.as_bytes()), ("count.lua", COUNT_LUA.as_bytes())];
                if d == Doc::Odt {
                    files.push(("content.xml", marked.as_bytes()));
                }
                let script = format!(
                    "set -e; cp {name} /tmp/{name}; {} pandoc /tmp/{name} -L read.lua -t gfm-raw_html --wrap=none -o /tmp/out/t; pandoc -f gfm /tmp/out/t -L count.lua -t plain -o /dev/null",
                    if d == Doc::Odt { format!("zip -q /tmp/{name} content.xml;") } else { String::new() }
                );
                let r = self.run(&files, &script)?;
                let text = said(&r, "t");
                // What a reader of the Markdown gets.
                let mut new = shape::of_text(&said(&r, "text"));
                new.counts = Counts::from_lines(&said(&r, "counts"));
                Ok(Made { data: text.into(), lost: shape::lost(&old, &new, Need::All), check: FULL, warn: None })
            }
            Doc::Xlsx | Doc::Ods => {
                self.not_flooded(d, data)?;
                let name = format!("f.{}", d.ext());
                // One file for each sheet, the cells as they are shown.
                let r = self.run(&[(&name, data)], &format!("set -e; parts {name} /tmp/out/p; mkdir /tmp/out/s; office 'csv:Text - txt - csv (StarCalc):44,34,76,1,,0,false,true,false,false,false,-1' /tmp/out/s {name}"))?;
                let parts = inside(&r, "p");
                let old = Self::shape(d, &parts);
                let sheets = inside(&r, "s");
                let mut names = Vec::new();
                shape::xml(&said(&parts, if d == Doc::Xlsx { "workbook.xml" } else { "content.xml" }), |t| {
                    if let shape::Tok::Open("sheet", a, _) = t { names.extend(shape::attr(a, "name")) }
                    if let shape::Tok::Open("table:table", a, _) = t { names.extend(shape::attr(a, "table:name")) }
                });
                let at = |file: &str| names.iter().position(|n| file == format!("f-{n}.csv"));
                let mut sorted: Vec<_> = sheets.iter().map(|(f, b)| (at(f).unwrap_or(usize::MAX), f.trim_start_matches("f-").trim_end_matches(".csv"), String::from_utf8_lossy(b))).collect();
                sorted.sort();
                let (mut text, mut new) = (String::new(), Shape::default());
                for (_, sheet, csv) in &sorted {
                    let rows = csv_rows(csv);
                    new.counts.sheets += 1;
                    new.counts.cells += rows.iter().flatten().filter(|c| !c.trim().is_empty()).count() as u32;
                    text += &format!("Sheet: {sheet}\n");
                    for r in rows {
                        let line = r.iter().map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" | ");
                        text += line.trim_end_matches([' ', '|']);
                        text.push('\n');
                    }
                    text.push('\n');
                }
                new.words = shape::of_text(&text).words;
                // Values are shown, not formulas; that is what a reader expects.
                new.counts.formulas = old.counts.formulas;
                Ok(Made { data: text.into(), lost: shape::lost(&old, &new, Need::All), check: FULL_SHEET, warn: None })
            }
            Doc::Markdown | Doc::Csv => Ok(Made { data: data.to_vec(), lost: vec![], check: NONE, warn: None }),
        }
    }

    /// An old format in the new one.
    fn renew(&self, d: Doc, ext: &str, data: &[u8]) -> Result<Vec<u8>, String> {
        let name = format!("f.{}", if data.starts_with(b"{\\rtf") { "rtf" } else { d.ext() });
        let r = self.run(&[(&name, data)], &format!("office {ext} /tmp/out {name}"))?;
        r.into_iter().find(|(n, _)| *n == format!("f.{ext}")).map(|(_, b)| b).ok_or_else(|| "it could not be opened".into())
    }

    /// The new file. `pictures` are those that a Markdown file names. The same `key` gives the very
    /// same file again.
    pub fn export(&self, key: &str, d: Doc, data: &[u8], pictures: &[(String, Vec<u8>)], format: &str) -> Result<Made, String> {
        let mut last = self.last.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, m)) = last.as_ref().filter(|(k, _)| k == key) {
            return Ok(m.clone());
        }
        let m = self.make(d, data, pictures, format)?;
        *last = Some((key.to_string(), m.clone()));
        Ok(m)
    }

    /// For another thread, with a memory of its own for the last export.
    pub fn twin(&self) -> Converters {
        Converters { root: self.root.clone(), last: Mutex::new(None), last_edit: Mutex::new(None), last_sheets: Mutex::new(None) }
    }

    #[cfg(test)]
    pub fn forget(&self) {
        *self.last.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self.last_edit.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// The XML inside an office file, by name. The list of the zip is checked before.
    pub fn unpack(&self, data: &[u8]) -> Result<Parts, String> {
        xml::zip_list(data)?;
        Ok(parts_in(&self.run(&[("f.zip", data)], "flat /tmp/w/f.zip /tmp/out/p")?, "p"))
    }

    /// The same file with new texts for some parts; `gone` are taken out. All other parts must
    /// still be there byte for byte.
    pub fn pack(&self, data: &[u8], changed: &Changed, gone: &[&str]) -> Result<Vec<u8>, String> {
        let names: Vec<String> = changed.iter().map(|c| format!("n/{}", c.0)).collect();
        let list = gone.join("\n");
        let mut files: Vec<(&str, &[u8])> = vec![("f.zip", data), ("gone", list.as_bytes())];
        files.extend(names.iter().zip(changed).map(|(n, c)| (n.as_str(), c.1.as_bytes())));
        let drop = if gone.is_empty() { "" } else { "zip -q -d /tmp/w/f.zip -@ < gone >&2;" };
        let r = self.run(&files, &format!("set -e; {drop} put /tmp/w/f.zip n; cp f.zip /tmp/out/r"))?;
        let new = r.into_iter().next().ok_or("nothing came out")?.1;
        xml::same_parts(data, &new, &changed.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), gone)?;
        Ok(new)
    }

    /// What LibreOffice calculates for some versions of a spreadsheet: each as the XML of an ods
    /// and, for an Excel file, of an xlsx file.
    pub fn calculate(&self, ext: &str, data: &[u8], versions: &[Changed]) -> Result<Vec<(Parts, Parts)>, String> {
        let mut files: Vec<(String, &[u8])> = vec![("f.zip".into(), data)];
        for (i, v) in versions.iter().enumerate() {
            files.extend(v.iter().map(|(n, t)| (format!("n{i}/{n}"), t.as_bytes())));
        }
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), *b)).collect();
        let n: Vec<String> = (0..versions.len()).map(|i| i.to_string()).collect();
        let all = n.join(" ");
        let names = n.iter().map(|i| format!("v{i}.{ext}")).collect::<Vec<_>>().join(" ");
        let excel = if ext == "ods" { String::new() } else { format!("$lo --convert-to xlsx --outdir /tmp/x1 {names} >&2; for i in {all}; do flat /tmp/x1/v$i.xlsx /tmp/out/x$i; done;") };
        let r = self.run(&files, &format!("set -e; lo='soffice -env:UserInstallation=file:///tmp/lo --headless --norestore'; for i in {all}; do cp f.zip v$i.{ext}; [ ! -d n$i ] || put /tmp/w/v$i.{ext} n$i; done; $lo --convert-to ods --outdir /tmp/o1 {names} >&2; for i in {all}; do flat /tmp/o1/v$i.ods /tmp/out/o$i; done; {excel}"))?;
        Ok(n.iter().map(|i| (parts_in(&r, &format!("o{i}")), parts_in(&r, &format!("x{i}")))).collect())
    }

    /// An Excel file with long texts that many cells point to keeps LibreOffice busy for more than a
    /// minute, only to fail. Looked at here first, and only when its texts are long.
    fn not_flooded(&self, d: Doc, data: &[u8]) -> Result<(), String> {
        let long = |e: &xml::Entry| e.size > 300_000 && e.name.to_lowercase().ends_with("sharedstrings.xml");
        if d != Doc::Xlsx || !xml::zip_list(data).is_ok_and(|l| l.iter().any(long)) {
            return Ok(());
        }
        // Any other fault is for the converter to find: it can read more than we can.
        match self.unpack(data).and_then(|p| sheets::read_xlsx(&p)) {
            Err(e) if e == sheets::TOO_MUCH => Err(e),
            _ => Ok(()),
        }
    }

    /// A spreadsheet as the XML of an ods file, with its cells as they are shown.
    pub fn as_ods(&self, d: Doc, data: &[u8]) -> Result<String, String> {
        self.not_flooded(d, data)?;
        let name = format!("f.{}", d.ext());
        let make = if d == Doc::Ods { format!("cp {name} /tmp/o.ods") } else { format!("office ods /tmp/o1 {name}; mv /tmp/o1/f.ods /tmp/o.ods") };
        let r = self.run(&[(&name, data)], &format!("set -e; {make}; flat /tmp/o.ods /tmp/out/p"))?;
        parts_in(&r, "p").remove("content.xml").ok_or_else(|| "it could not be opened".into())
    }

    /// A new spreadsheet from CSV text.
    pub fn new_sheet(&self, key: &str, csv: &[u8], format: &str) -> Result<Made, String> {
        self.export(key, Doc::Csv, csv, &[], format)
    }

    fn make(&self, d: Doc, data: &[u8], pictures: &[(String, Vec<u8>)], format: &str) -> Result<Made, String> {
        if format == "txt" {
            if d == Doc::Markdown {
                return self.from_markdown(data, pictures, "txt");
            }
            return self.read(d, data);
        }
        let target = Doc::of(Path::new(&format!("x.{format}"))).ok_or("this format is not possible")?;
        match d {
            Doc::Markdown => self.from_markdown(data, pictures, format),
            Doc::OldText | Doc::OldSheet => {
                let (new, ext) = if d == Doc::OldText { (Doc::Docx, "docx") } else { (Doc::Xlsx, "xlsx") };
                let up = self.renew(d, ext, data)?;
                let made = if new == target { Made { data: up, lost: vec![], check: NONE, warn: None } } else { self.make(new, &up, &[], format)? };
                Ok(Made { check: NONE, ..made })
            }
            _ => {
                let name = format!("f.{}", d.ext());
                let look = if target == Doc::Pdf { "fc-list : charset > /tmp/out/fonts; pdftotext -enc UTF-8 /tmp/out/n/f.pdf /tmp/out/t".to_string() } else { format!("parts /tmp/out/n/f.{format} /tmp/out/q") };
                // Commas between the fields, UTF-8; else LibreOffice would ask.
                let first = if d == Doc::Csv { String::new() } else { format!("parts {name} /tmp/out/p;") };
                let columns = if d == Doc::Csv { text_columns(&csv_rows(&String::from_utf8_lossy(data))) } else { String::new() };
                let office = if d == Doc::Csv { format!("soffice -env:UserInstallation=file:///tmp/lo --headless --norestore --infilter='Text - txt - csv (StarCalc):44,34,76,1,{columns}' --convert-to {format} --outdir /tmp/out/n {name} >&2") } else { format!("office {format} /tmp/out/n {name}") };
                let r = self.run(&[(&name, data)], &format!("set -e; {first} mkdir -p /tmp/out/n; {office}; {look}"))?;
                let new = inside(&r, "n").into_iter().next().ok_or("it could not be opened")?.1;
                let old = if d == Doc::Csv { sheet_of(&csv_rows(&String::from_utf8_lossy(data))) } else { Self::shape(d, &inside(&r, "p")) };
                let (now, need, check) = match target {
                    Doc::Pdf => (shape::of_pages(&said(&r, "t")), Need::Words, WORDS),
                    t => (Self::shape(t, &inside(&r, "q")), Need::All, if t.is_sheet() { FULL_SHEET } else { FULL }),
                };
                let mut lost = shape::lost(&old, &now, need);
                if target == Doc::Pdf {
                    lost.extend(boxes(&old, &said(&r, "fonts")));
                }
                Ok(Made { data: new, lost, check, warn: (old.edits && target == Doc::Pdf).then_some(EDITS) })
            }
        }
    }

    fn from_markdown(&self, data: &[u8], pictures: &[(String, Vec<u8>)], format: &str) -> Result<Made, String> {
        let mut files: Vec<(&str, &[u8])> = vec![("f.md", data), ("count.lua", COUNT_LUA.as_bytes()), ("pictures.lua", PICTURES_LUA.as_bytes())];
        files.extend(pictures.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
        // Typst needs the name of a font; without one Pandoc's page setup stops with an error.
        let (options, look) = match format {
            "pdf" => ("--pdf-engine=typst -V mainfont='Libertinus Serif'", "fc-list : charset > /tmp/out/fonts; pdftotext -enc UTF-8 /tmp/out/n/f.pdf /tmp/out/t"),
            "txt" => ("-t plain --wrap=none", "cp /tmp/out/n/f.txt /tmp/out/t"),
            "docx" => ("", "parts /tmp/out/n/f.docx /tmp/out/q"),
            _ => ("", "parts /tmp/out/n/f.odt /tmp/out/q"),
        };
        let from = "-f gfm+yaml_metadata_block";
        let r = self.run(&files, &format!("set -e; mkdir /tmp/out/n; pandoc {from} f.md -L count.lua -t plain -o /dev/null; pandoc -s {from} {options} -L pictures.lua f.md -o /tmp/out/n/f.{format}; {look}"))?;
        let mut old = shape::of_text(&said(&r, "text"));
        old.counts = Counts::from_lines(&said(&r, "counts"));
        let new = inside(&r, "n").into_iter().next().ok_or("nothing came out")?.1;
        let (now, need, check) = match format {
            "pdf" | "txt" => (shape::of_pages(&said(&r, "t")), Need::Words, WORDS),
            "docx" => (Self::shape(Doc::Docx, &inside(&r, "q")), Need::All, FULL),
            _ => (Self::shape(Doc::Odt, &inside(&r, "q")), Need::All, FULL),
        };
        let mut lost = shape::lost(&old, &now, need);
        if need == Need::Words && old.counts.html > 0 {
            lost.insert(0, format!("{} {} of HTML", old.counts.html, if old.counts.html == 1 { "piece" } else { "pieces" }));
        }
        if format == "pdf" {
            lost.extend(boxes(&old, &said(&r, "fonts")));
        }
        let gone = said(&r, "gone");
        if !gone.is_empty() {
            lost.retain(|l| !l.contains("picture"));
            lost.insert(0, format!("the pictures that could not be opened: {}", gone.lines().take(5).collect::<Vec<_>>().join(", ")));
        }
        Ok(Made { data: new, lost, check, warn: None })
    }
}

/// The text of a PDF is right even where the page shows an empty box, so look at the fonts too.
fn boxes(old: &Shape, fonts: &str) -> Option<String> {
    let c = shape::no_font(old, fonts);
    let some: String = c.iter().take(12).collect();
    (!c.is_empty()).then(|| format!("{} characters that no font here has, shown as empty boxes ({some})", c.len()))
}

/// Runs of spaces in a PDF's layout say little and fill the prompt.
fn squeeze(t: &str) -> String {
    let mut out = String::new();
    let mut empty = 0;
    for l in t.lines() {
        let l = l.trim_end();
        empty = if l.trim().is_empty() { empty + 1 } else { 0 };
        if empty > 1 {
            continue;
        }
        let mut n = 0;
        for c in l.chars() {
            n = if c == ' ' { n + 1 } else { 0 };
            if n <= 3 {
                out.push(c);
            }
        }
        out.push('\n');
    }
    out
}

pub fn csv_rows(t: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut it = t.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted && it.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// A number that a spreadsheet would change: 007 becomes 7, and only 15 digits are kept.
fn fragile(c: &str) -> bool {
    let c = c.trim();
    let digits = c.chars().filter(char::is_ascii_digit).count();
    digits > 0 && c.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ' ')) && (digits > 15 || c.starts_with('+') || c.contains(' ') || (c.starts_with('0') && digits > 1 && !c.starts_with("0.")))
}

/// Those columns are read as text (`2` in LibreOffice's list of columns).
fn text_columns(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    let bad = |i: usize| rows.iter().any(|r| r.get(i).is_some_and(|c| fragile(c)));
    (0..n).filter(|i| bad(*i)).map(|i| format!("{}/2", i + 1)).collect::<Vec<_>>().join("/")
}

fn sheet_of(rows: &[Vec<String>]) -> Shape {
    let mut s = Shape::default();
    s.counts.sheets = 1;
    for c in rows.iter().flatten().filter(|c| !c.trim().is_empty()) {
        s.counts.cells += 1;
        // Numbers and dates may be written in another way.
        let wordy = !c.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '=' | '.')) && c.chars().any(char::is_alphabetic);
        if wordy || fragile(c) {
            shape::words(c, &mut s);
        }
    }
    s
}

/// The pictures that a Markdown text names: `![…](name)`. Addresses on the web are left out.
pub fn picture_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for piece in text.split("![").skip(1) {
        let Some((_, r)) = piece.split_once("](") else { continue };
        let r = r.trim_start();
        let name = match r.strip_prefix('<') {
            Some(r) => r.split('>').next(),
            None => r.split([')', ' ', '\n', '"']).next(),
        };
        let name = name.unwrap_or("").replace("%20", " ");
        let name = name.trim_start_matches("./").to_string();
        // Only pictures beside the file or below it.
        let near = !name.is_empty() && Path::new(&name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if near && !name.contains("://") && !name.starts_with("data:") && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}
