//! Conversions and the check that nothing was lost, with the real converters (D71). They are not in
//! the repo: `scripts/build-converters.sh` makes them. Without them these tests say so and pass.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::convert::{Converters, Doc, csv_rows, picture_names};
use crate::shape::{self, Counts, Need};

pub fn office() -> Option<Converters> {
    let root = std::env::var("AGENTOS_CONVERTERS").map(PathBuf::from).unwrap_or_else(|_| crate::config::home().join(".local/share/agentos/converters"));
    match Converters::new(root) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("NOT TESTED, no converters: {e}");
            None
        }
    }
}

const SOURCES: [(&str, &[u8]); 14] = [
    ("plain.md", include_bytes!("../testdata/plain.md")),
    ("full.md", include_bytes!("../testdata/full.md")),
    ("html.md", include_bytes!("../testdata/html.md")),
    ("world.md", include_bytes!("../testdata/world.md")),
    ("plain.csv", include_bytes!("../testdata/plain.csv")),
    ("hard.csv", include_bytes!("../testdata/hard.csv")),
    ("office.fodt", include_bytes!("../testdata/office.fodt")),
    ("tables.fodt", include_bytes!("../testdata/tables.fodt")),
    ("book.fods", include_bytes!("../testdata/book.fods")),
    ("word.xml", include_bytes!("../testdata/word.xml")),
    ("word-styles.xml", include_bytes!("../testdata/word-styles.xml")),
    ("pic.png", include_bytes!("../testdata/pic.png")),
    ("make.sh", include_bytes!("../testdata/make.sh")),
    ("big.md", b""),
];

/// All test files, the office ones freshly made.
pub fn files(c: &Converters) -> &'static HashMap<String, Vec<u8>> {
    static F: OnceLock<HashMap<String, Vec<u8>>> = OnceLock::new();
    F.get_or_init(|| {
        let made = c.try_run(&SOURCES, "bash make.sh").expect("the test files could not be made");
        let mut f: HashMap<String, Vec<u8>> = SOURCES.iter().map(|(n, b)| (n.to_string(), b.to_vec())).chain(made).collect();
        let mut big = String::new();
        for i in 0..400 {
            big += &format!("## Part {i}\n\nParagraph number {i} has some words. {}\n\n| Key | Value |\n|---|---|\n| k{i} | {i} |\n\n- point {i}\n\n", "More text follows here. ".repeat(20));
        }
        f.insert("big.md".into(), big.into());
        f
    })
}

/// The new file, or what went wrong.
fn export(c: &Converters, name: &str, format: &str) -> Result<crate::convert::Made, String> {
    let f = files(c);
    let pictures: Vec<_> = picture_names(&String::from_utf8_lossy(&f[name])).into_iter().filter_map(|n| Some((n.clone(), f.get(&n)?.clone()))).collect();
    c.export(&format!("{name}{format}"), Doc::of(Path::new(name)).unwrap(), &f[name], &pictures, format)
}

/// One line for each conversion; with AGENTOS_TABLE=1 and --nocapture it is the table of the report.
#[test]
fn all_files_convert_and_losses_are_said() {
    let Some(c) = office() else { return };
    let keep = std::env::var("AGENTOS_KEEP").ok();
    #[rustfmt::skip]
    let want: &[(&str, &str, &[&str])] = &[
        ("plain.md", "pdf", &[]), ("plain.md", "docx", &[]), ("plain.md", "odt", &[]), ("plain.md", "txt", &[]),
        ("full.md", "pdf", &[]), ("full.md", "docx", &[]), ("full.md", "odt", &[]),
        ("html.md", "pdf", &["HTML", "missing.png"]), ("html.md", "docx", &["HTML", "missing.png"]),
        ("world.md", "pdf", &[]), ("world.md", "docx", &[]),
        ("big.md", "pdf", &[]), ("big.md", "docx", &[]),
        ("plain.csv", "xlsx", &[]), ("plain.csv", "ods", &[]), ("plain.csv", "pdf", &[]),
        ("hard.csv", "xlsx", &[]), ("hard.csv", "ods", &[]),
        ("full.docx", "read", &[]), ("full.docx", "pdf", &[]), ("full.docx", "odt", &[]),
        ("full.odt", "read", &[]), ("full.odt", "pdf", &[]), ("full.odt", "docx", &[]),
        ("full.pdf", "read", &[]),
        ("office.odt", "read", &["comment", "header or footer", "box"]), ("office.odt", "pdf", &[]), ("office.odt", "docx", &[]),
        ("office.docx", "read", &["comment", "header or footer"]), ("office.docx", "pdf", &[]), ("office.docx", "odt", &[]),
        ("office.doc", "read", &["comment", "header or footer"]), ("office.doc", "docx", &[]),
        ("office.rtf", "read", &["comment", "header or footer"]), ("office.rtf", "odt", &[]),
        ("tables.odt", "read", &["1 of 4 tables"]), ("tables.odt", "docx", &[]),
        ("tables.docx", "read", &["1 of 4 tables"]), ("tables.docx", "odt", &[]),
        ("word.docx", "read", &[]), ("word.docx", "odt", &[]), ("word.docx", "pdf", &[]),
        ("book.xlsx", "read", &[]), ("book.xlsx", "ods", &[]), ("book.xlsx", "pdf", &[]),
        ("book.ods", "read", &[]), ("book.ods", "xlsx", &[]),
        ("book.xls", "read", &[]), ("book.xls", "ods", &[]),
        ("broken.docx", "read", &["ERROR"]), ("broken.docx", "pdf", &["ERROR"]),
        ("scan.pdf", "read", &["ERROR", "no text"]),
    ];
    let mut wrong = Vec::new();
    for (name, to, say) in want {
        let start = std::time::Instant::now();
        let r = if *to == "read" { c.read(Doc::of(Path::new(name)).unwrap(), &files(&c)[*name]) } else { export(&c, name, to) };
        let ms = start.elapsed().as_millis();
        let got = match &r {
            Ok(m) => m.lost.join("; "),
            Err(e) => format!("ERROR {e}"),
        };
        println!("| {name} | {to} | {} | {ms} ms |", if got.is_empty() { if r.as_ref().is_ok_and(|m| m.check.is_empty()) { "not compared" } else { "-" } } else { &got });
        if let (Some(k), Ok(m)) = (&keep, &r) {
            std::fs::write(format!("{k}/{name}.{}", if *to == "read" { "read.txt" } else { to }), &m.data).unwrap();
        }
        if say.is_empty() != got.is_empty() || !say.iter().all(|s| got.contains(s)) {
            wrong.push(format!("{name} → {to}: {got:?}, expected {say:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Without our help the converters lose things and say nothing. The check must find it.
#[test]
fn known_faults_are_found() {
    let Some(c) = office() else { return };
    let f = files(&c);
    let count: &[u8] = include_bytes!("count.lua");
    let shape = |parts: Vec<(String, Vec<u8>)>, odt: bool| {
        let p: Vec<_> = parts.iter().filter_map(|(n, b)| Some((n.strip_prefix("p/")?.to_string(), b.clone()))).collect();
        let get = |k: &str| parts.iter().find(|(n, _)| n == k).map(|(_, b)| String::from_utf8_lossy(b).into_owned()).unwrap();
        let mut new = shape::of_text(&get("text"));
        new.counts = Counts::from_lines(&get("counts"));
        (if odt { shape::of_odt(&p) } else { shape::of_docx(&p) }, new)
    };
    // 1. Pandoc drops the header row of a table in a LibreOffice file.
    let r = c.try_run(&[("a.odt", &f["full.odt"]), ("count.lua", count)], "parts a.odt /tmp/out/p; pandoc a.odt -t gfm -o a.md; pandoc -f gfm a.md -L count.lua -t plain -o /dev/null").unwrap();
    let (old, new) = shape(r, true);
    assert_eq!((old.counts.tables, old.counts.table_heads), (1, 1));
    let lost = shape::lost(&old, &new, Need::All);
    assert!(lost.contains(&"the table header row".to_string()), "{lost:?}");
    // The reading keeps it.
    let ours = c.read(Doc::Odt, &f["full.odt"]).unwrap();
    let text = String::from_utf8(ours.data).unwrap();
    let head = text.lines().position(|l| l.contains("Name") && l.contains("Amount")).expect("no header row");
    assert!(text.lines().nth(head + 1).unwrap().contains("---"), "{text}");
    assert_eq!(text.matches("Amount").count(), 1);
    assert!(!text.contains('\u{e0a7}'));
    // 2. Over Word to Markdown the title is gone.
    let r = c.try_run(&[("a.odt", &f["full.odt"]), ("count.lua", count)], "parts a.odt /tmp/out/p; mkdir n; office docx n a.odt; pandoc n/a.docx -t gfm -o a.md; pandoc -f gfm a.md -L count.lua -t plain -o /dev/null").unwrap();
    let (old, new) = shape(r, true);
    let lost = shape::lost(&old, &new, Need::All).join("; ");
    assert!(lost.contains("yearly"), "{lost}");
}

/// Values stay under their own heading, also with merged cells, and no header is invented.
#[test]
fn tables_are_read_as_they_look() {
    let Some(c) = office() else { return };
    for (d, name) in [(Doc::Odt, "tables.odt"), (Doc::Docx, "tables.docx")] {
        let t = String::from_utf8(c.read(d, &files(&c)[name]).unwrap().data).unwrap();
        let rows: Vec<Vec<&str>> = t.lines().filter(|l| l.starts_with('|') && !l.contains("---")).map(|l| l.trim_matches('|').split('|').map(str::trim).collect()).collect();
        assert_eq!(rows[..3], [vec!["Region", "", "Total"], vec!["North", "East", "7"], vec!["First / Second", "West", "9"]], "{name}");
        assert_eq!(rows[3..6], [vec!["", ""], vec!["no", "header"], vec!["here", "either"]], "{name}");
    }
}

/// One thing taken out of a good file at a time: each one is found.
#[test]
fn every_kind_of_loss_is_found() {
    let Some(c) = office() else { return };
    let md = String::from_utf8(files(&c)["full.md"].clone()).unwrap();
    let docx = |t: &str| {
        let r = c.try_run(&[("f.md", t.as_bytes()), ("pic.png", &files(&c)["pic.png"])], "pandoc -s -f gfm+yaml_metadata_block f.md -o f.docx; parts f.docx /tmp/out/p").unwrap();
        shape::of_docx(&r.into_iter().map(|(n, b)| (n.trim_start_matches("p/").to_string(), b)).collect::<Vec<_>>())
    };
    let all = docx(&md);
    assert_eq!(shape::lost(&all, &all, Need::All), Vec::<String>::new());
    for (from, to, say) in [
        ("## Numbers", "Numbers", "1 of 2 headings"),
        ("2. Second step", "Second step", "list items"),
        ("[the web page](https://example.org/report)", "the web page", "the link"),
        ("![A picture](pic.png)", "A picture", "the picture"),
        ("note.[^1]", "note.", "the footnote"),
        ("| Name | Amount |\n|:-----|-------:|\n| Tea  |      3 |\n| Milk |      5 |", "Name Amount Tea 3 Milk 5", "the table"),
        ("| Name | Amount |\n|:-----|-------:|\n", "| | |\n|---|---|\n| Name | Amount |\n", "the table header row"),
        ("The year was good.", "The year was.", "1 word (good)"),
    ] {
        assert!(md.contains(from), "{from}");
        let lost = shape::lost(&all, &docx(&md.replace(from, to)), Need::All).join("; ");
        assert!(lost.contains(say), "{from}: {lost:?}, expected {say}");
    }
}

#[test]
fn the_sandbox_holds() {
    let Some(c) = office() else { return };
    let home = std::env::var("HOME").unwrap();
    let r = c.try_run(&[("a", b"x")], &format!("ls -A '{home}' /home /var/home > /tmp/out/home 2>/dev/null; ls /sys/class/net /proc/net/dev 2>/dev/null > /dev/null; cat /proc/net/dev > /tmp/out/net; (echo > /dev/tcp/1.1.1.1/53) 2>/dev/null && echo yes > /tmp/out/open; touch /usr/x /tmp/in/y 2>/dev/null && echo yes > /tmp/out/write; env > /tmp/out/env; ln -s /etc/passwd /tmp/out/link; mkfifo /tmp/out/pipe; ps ax 2>/dev/null | wc -l > /tmp/out/ps; true")).unwrap();
    let get = |k: &str| r.iter().find(|(n, _)| n == k).map(|(_, b)| String::from_utf8_lossy(b).into_owned());
    assert!(!get("home").unwrap().contains("Documents"));
    assert_eq!(get("net").unwrap().lines().filter(|l| l.contains(':')).count(), 1, "only lo");
    assert_eq!((get("open"), get("write"), get("link"), get("pipe")), (None, None, None, None));
    assert!(!get("env").unwrap().contains("DBUS"));
    // Too much is stopped.
    assert!(c.try_run(&[("a", b"x")], "head -c 300000000 /dev/zero > /tmp/out/big").is_err());
    assert!(c.try_run(&[("a", b"x")], "for i in 1 2 3; do head -c 90000000 /dev/zero > /tmp/out/$i; done").is_err());
    assert!(c.try_run(&[("../a", b"x")], "true").is_err());
}

#[test]
fn csv_keeps_what_a_spreadsheet_would_change() {
    let rows = csv_rows("a,\"b, c\"\r\n\"say \"\"hi\"\"\nyou\",007\n");
    assert_eq!(rows, [vec!["a", "b, c"], vec!["say \"hi\"\nyou", "007"]]);
    let Some(c) = office() else { return };
    let m = c.export("t", Doc::Csv, b"Code,N\n007,1\n010,2\n", &[], "xlsx").unwrap();
    let back = c.read(Doc::Xlsx, &m.data).unwrap();
    assert_eq!(String::from_utf8(back.data).unwrap().lines().skip(1).take(3).collect::<Vec<_>>(), ["Code | N", "007 | 1", "010 | 2"]);
}

#[test]
fn missing_fonts_are_found() {
    let s = shape::of_text("aé你 \u{200d}😀");
    assert_eq!(shape::no_font(&s, ":charset=20-7e a0-17f\n:charset=4f60\n"), ['😀']);
}

#[test]
fn picture_names_stay_near() {
    assert_eq!(picture_names("![a](x.png) ![b](./sub/y%20z.png \"t\") ![c](/etc/passwd) ![d](../up.png) ![e](https://e.org/i.png) ![f](<a b.png>) [no](n.png)"), ["x.png", "sub/y z.png", "a b.png"]);
}

#[test]
fn repeated_texts_are_not_lost() {
    let Some(c) = office() else { return };
    let csv = "a,x y,x y\n".repeat(5) + "b,x,\nb,x,\n";
    let mut made = std::collections::HashMap::new();
    for f in ["xlsx", "ods"] {
        let m = c.export(f, Doc::Csv, csv.as_bytes(), &[], f).unwrap();
        assert_eq!(m.lost, Vec::<String>::new(), "csv to {f}");
        made.insert(f, m.data);
    }
    assert_eq!(c.export("1", Doc::Xlsx, &made["xlsx"], &[], "ods").unwrap().lost, Vec::<String>::new());
    assert_eq!(c.export("2", Doc::Ods, &made["ods"], &[], "xlsx").unwrap().lost, Vec::<String>::new());
}
