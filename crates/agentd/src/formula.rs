//! The places in a formula: which cells it uses, the same formula for another cell, and the two
//! ways to write one, Excel's (`=SUM(A1:B2,C3)`) and that of LibreOffice files (`of:=SUM([.A1:.B2];[.C3])`).

use std::ops::Range;

/// `A1`, or one side of `A:B` or `3:5`. Rows and columns count from 0; the flag is the `$`.
#[derive(Debug, Clone, PartialEq)]
pub struct Atom {
    pub at: Range<usize>,
    /// With the name of the sheet before it.
    whole: usize,
    pub sheet: Option<String>,
    pub col: Option<(u32, bool)>,
    pub row: Option<(u32, bool)>,
}

/// New functions have a longer name in the file.
const NEW: [&str; 45] = [
    "XLOOKUP", "XMATCH", "IFS", "SWITCH", "MAXIFS", "MINIFS", "CONCAT", "TEXTJOIN", "IFNA", "XOR", "DAYS", "ISOWEEKNUM", "NUMBERVALUE", "CEILING.MATH", "FLOOR.MATH", "STDEV.S", "STDEV.P", "VAR.S", "VAR.P", "MODE.SNGL",
    "PERCENTILE.INC", "PERCENTILE.EXC", "PERCENTRANK.INC", "PERCENTRANK.EXC", "QUARTILE.INC", "QUARTILE.EXC", "RANK.EQ", "RANK.AVG", "COVARIANCE.P", "COVARIANCE.S", "NORM.DIST", "NORM.INV", "NORM.S.DIST", "NORM.S.INV", "T.TEST", "T.DIST", "T.INV",
    "CHISQ.DIST", "CHISQ.INV", "CHISQ.TEST", "F.TEST", "POISSON.DIST", "BINOM.DIST", "FORECAST.LINEAR", "SHEETS",
];
/// They fill more than one cell, or name things of their own: one cell cannot hold that in an Excel file.
const WIDE: [&str; 20] = ["FILTER", "SORT", "SORTBY", "UNIQUE", "SEQUENCE", "RANDARRAY", "LET", "LAMBDA", "TEXTSPLIT", "VSTACK", "HSTACK", "TOCOL", "TOROW", "WRAPROWS", "WRAPCOLS", "TAKE", "DROP", "EXPAND", "MAP", "BYROW"];

pub fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.iter().rev().map(|b| *b as char).collect()
}

pub fn a1(r: u32, c: u32) -> String {
    format!("{}{}", col_name(c), r + 1)
}

pub const MAX_ROW: u32 = 1_048_576;
pub const MAX_COL: u32 = 16_384;

fn col_of(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some(s.bytes().fold(0, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as u32 + 1) - 1).filter(|c| *c < MAX_COL)
}

/// `$B7`, `B`, `7`: column and row, each with its `$`.
type Side = (Option<(u32, bool)>, Option<(u32, bool)>);
pub fn side(s: &str) -> Option<Side> {
    let (abs, t) = s.strip_prefix('$').map_or((false, s), |t| (true, t));
    let n = t.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(t.len());
    let (l, r) = t.split_at(n);
    let col = if l.is_empty() { None } else { Some((col_of(l)?, abs)) };
    let (abs_r, r) = if col.is_none() { (abs, r) } else { r.strip_prefix('$').map_or((false, r), |t| (true, t)) };
    let row = if r.is_empty() { None } else { Some((r.parse::<u32>().ok().filter(|_| r.bytes().all(|b| b.is_ascii_digit())).filter(|n| (1..=MAX_ROW).contains(n))? - 1, abs_r)) };
    (col.is_some() || row.is_some()).then_some((col, row))
}

/// The places in a formula of an Excel file (without `=`). The flag: it may also use cells that
/// cannot be seen here, through a name, a table or INDIRECT.
pub fn atoms(f: &str) -> (Vec<Atom>, bool) {
    let b = f.as_bytes();
    let (mut out, mut dark, mut i) = (Vec::<Atom>::new(), false, 0);
    let mut sheet: Option<(String, usize)> = None;
    let word = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'$' | b'\\' | b'?') || c >= 128;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1 + f[i + 1..].find('"').map_or(f.len() - i - 1, |n| n + 1);
            }
            b'\'' => {
                let (start, mut name) = (i, String::new());
                i += 1;
                while i < b.len() {
                    let e = f[i..].find('\'').map_or(f.len(), |n| n + i);
                    name += &f[i..e];
                    i = (e + 1).min(b.len());
                    if b.get(i) != Some(&b'\'') {
                        break;
                    }
                    name.push('\'');
                    i += 1;
                }
                if b.get(i) == Some(&b'!') {
                    i += 1;
                    dark |= name.contains('[') || name.contains(':');
                    sheet = Some((name, start));
                }
            }
            b'[' => {
                dark = true;
                let mut n = 0;
                while i < b.len() {
                    n += (b[i] == b'[') as i32 - (b[i] == b']') as i32;
                    i += 1;
                    if n == 0 {
                        break;
                    }
                }
            }
            b'#' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'/' | b'!' | b'?')) {
                    i += 1;
                    if matches!(b[i - 1], b'!' | b'?') {
                        break;
                    }
                }
            }
            c if word(c) => {
                let start = i;
                while i < b.len() && word(b[i]) {
                    i += 1;
                }
                let w = &f[start..i];
                let next = b.get(i).copied();
                if next == Some(b'!') {
                    i += 1;
                    sheet = Some((w.to_string(), start));
                    continue;
                }
                if next == Some(b'(') {
                    dark |= matches!(w.to_uppercase().as_str(), "INDIRECT" | "OFFSET");
                    continue;
                }
                let before = start > 0 && b[start - 1] == b':';
                let half = |s: &Side| s.0.is_some() != s.1.is_some();
                match side(w) {
                    Some(s) if !half(&s) || next == Some(b':') || before => {
                        // `Sheet!A1:B2`: the second belongs to the same sheet.
                        let old = if before { out.last().and_then(|a| a.sheet.clone()) } else { None };
                        let (name, whole) = sheet.take().map_or((old, start), |(n, s)| (Some(n), s));
                        out.push(Atom { at: start..i, whole, sheet: name, col: s.0, row: s.1 });
                    }
                    _ if w.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E')) && w.as_bytes()[0].is_ascii_digit() => {}
                    _ if matches!(w.to_uppercase().as_str(), "TRUE" | "FALSE") => {}
                    _ => dark = true,
                }
                sheet = None;
            }
            _ => i += 1,
        }
    }
    (out, dark)
}

/// Pairs `A1:B2`; a single place is a pair with itself.
fn areas<'a>(f: &str, v: &'a [Atom]) -> Vec<(&'a Atom, &'a Atom)> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < v.len() {
        let two = v.get(i + 1).filter(|n| f.get(v[i].at.end..n.at.start) == Some(":"));
        out.push((&v[i], two.unwrap_or(&v[i])));
        i += 1 + two.is_some() as usize;
    }
    out
}

/// May the formula, which stands on sheet `own`, use one of these cells?
pub fn uses(f: &str, own: &str, cells: &dyn Fn(&str, Range<u32>, Range<u32>) -> bool) -> bool {
    let (v, dark) = atoms(f);
    dark || areas(f, &v).iter().any(|(a, b)| {
        let span = |x: Option<(u32, bool)>, y: Option<(u32, bool)>, max: u32| match (x, y) {
            (Some((x, _)), Some((y, _))) => x.min(y)..x.max(y) + 1,
            _ => 0..max,
        };
        cells(a.sheet.as_deref().unwrap_or(own), span(a.row, b.row, MAX_ROW), span(a.col, b.col, MAX_COL))
    })
}

/// The formula as it reads `dr` rows down and `dc` columns to the right.
pub fn shifted(f: &str, dr: i64, dc: i64) -> Option<String> {
    let mut out = f.to_string();
    for a in atoms(f).0.iter().rev() {
        let go = |v: Option<(u32, bool)>, d: i64, max: u32| -> Option<Option<(u32, bool)>> {
            let Some((n, abs)) = v else { return Some(None) };
            let n = if abs { n as i64 } else { n as i64 + d };
            (0..max as i64).contains(&n).then_some(Some((n as u32, abs)))
        };
        let (c, r) = (go(a.col, dc, MAX_COL)?, go(a.row, dr, MAX_ROW)?);
        let d = |abs: bool| if abs { "$" } else { "" };
        let new = c.map(|(n, x)| format!("{}{}", d(x), col_name(n))).unwrap_or_default() + &r.map(|(n, x)| format!("{}{}", d(x), n + 1)).unwrap_or_default();
        out.replace_range(a.at.clone(), &new);
    }
    Some(out)
}

/// Function names outside of texts: `f` gets each and may give another.
fn functions(t: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let (mut out, mut word, mut quote) = (String::new(), String::new(), None);
    for c in t.chars() {
        if quote.is_none() && (c.is_ascii_alphanumeric() || matches!(c, '.' | '_')) {
            word.push(c);
            continue;
        }
        let w = std::mem::take(&mut word);
        out += &if c == '(' && quote.is_none() && !w.is_empty() { f(&w).unwrap_or(w) } else { w };
        match quote {
            Some(q) if q == c => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        out.push(c);
    }
    out + &word
}

/// A formula of the model for an Excel file, without `=`. `Err` = why it cannot be one.
pub fn check(f: &str) -> Result<String, String> {
    let (mut quote, mut n) = (None, 0i32);
    for c in f.chars() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => n += 1,
            (None, ')') => n -= 1,
            _ => {}
        }
        if n < 0 {
            return Err("a bracket is closed that was not opened".into());
        }
    }
    if f.trim().is_empty() || quote.is_some() || n != 0 {
        return Err(if quote.is_some() { "a quote is not closed" } else if n != 0 { "a bracket is not closed" } else { "it is empty" }.into());
    }
    let mut wide = None;
    let out = functions(f.trim(), |w| {
        let u = w.to_uppercase();
        if WIDE.contains(&u.as_str()) {
            wide = Some(u.clone());
        }
        Some(if NEW.contains(&u.as_str()) { format!("_xlfn.{u}") } else { u })
    });
    match wide {
        Some(w) => Err(format!("the function {w} cannot be used here")),
        // `b7` becomes `B7`.
        None => shifted(&out, 0, 0).ok_or_else(|| "it names a cell that does not exist".into()),
    }
}

/// As a person writes it.
pub fn plain(f: &str) -> String {
    f.replace("_xlfn._xlws.", "").replace("_xlfn.", "").replace("COM.MICROSOFT.", "")
}

/// Changes the signs between arguments, not those in texts and names.
fn signs(t: &str, to_file: bool) -> String {
    let (mut out, mut quote, mut list) = (String::with_capacity(t.len()), None, false);
    for c in t.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None => list = (list || c == '{') && c != '}',
        }
        out.push(match (quote, to_file, list, c) {
            (None, true, _, ',') | (None, false, _, '|') => ';',
            (None, true, true, ';') => '|',
            (None, false, _, ';') => ',',
            _ => c,
        });
    }
    out
}

/// For the file of LibreOffice.
pub fn to_odf(f: &str) -> String {
    let f = plain(f);
    let v = atoms(&f).0;
    let (mut out, mut from) = (String::from("of:="), 0);
    for (a, b) in areas(&f, &v) {
        out += &signs(&f[from..a.whole], true);
        let name = a.sheet.as_ref().map(|s| if s.chars().all(|c| c.is_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit()) { format!("${s}") } else { format!("$'{}'", s.replace('\'', "''")) }).unwrap_or_default();
        out += &format!("[{name}.{}", &f[a.at.clone()]);
        if a.at != b.at {
            out += &format!(":.{}", &f[b.at.clone()]);
        }
        out.push(']');
        from = b.at.end;
    }
    out + &signs(&f[from..], true)
}

/// From the file of LibreOffice, without `=`.
pub fn from_odf(f: &str) -> String {
    let Some(f) = f.strip_prefix("of:=") else { return f.split_once('=').map_or(f, |x| x.1).to_string() };
    let (mut out, mut rest) = (String::new(), f);
    let mut quote = false;
    while let Some(i) = rest.find(['[', '"']) {
        out += &signs_in(&rest[..i], quote);
        if rest.as_bytes()[i] == b'"' {
            quote = !quote;
            out.push('"');
            rest = &rest[i + 1..];
            continue;
        }
        if quote {
            out.push('[');
            rest = &rest[i + 1..];
            continue;
        }
        let e = rest[i..].find(']').map_or(rest.len(), |e| e + i);
        let place = &rest[i + 1..e];
        // The last `.` of the first half ends the name of the sheet.
        let half = place.find(":.").or_else(|| place.rfind(':').filter(|n| place[..*n].matches('\'').count() % 2 == 0)).unwrap_or(place.len());
        let (a, b) = place.split_at(half);
        let (sheet, cell) = a.rsplit_once('.').unwrap_or(("", a));
        let sheet = sheet.trim_start_matches('$');
        if !sheet.is_empty() {
            out += &format!("{sheet}!");
        }
        out += cell;
        if !b.is_empty() {
            out += &format!(":{}", b[1..].rsplit_once('.').map_or(&b[1..], |x| x.1));
        }
        rest = rest.get(e + 1..).unwrap_or("");
    }
    plain(&(out + &signs_in(rest, quote)))
}

fn signs_in(t: &str, quote: bool) -> String {
    if quote { t.to_string() } else { signs(t, false) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_found() {
        for (n, s) in [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA"), (16_383, "XFD")] {
            assert_eq!((col_name(n).as_str(), col_of(s)), (s, Some(n)));
        }
        let hit = |f: &str, r: u32, c: u32| uses(f, "S", &|s, rows, cols| s == "S" && rows.contains(&r) && cols.contains(&c));
        assert!(hit("SUM(A1:B9)*2", 8, 1) && !hit("SUM(A1:B9)*2", 9, 1));
        assert!(hit("SUM(B:B)", 700, 1) && hit("3:5", 3, 900) && !hit("\"A1\"&LOG10(C7)", 0, 0));
        assert!(!hit("Other!A1+'My S'!A1", 0, 0) && hit("S!$A$1", 0, 0));
        assert!(hit("Total*2", 5, 5) && hit("Table1[Price]", 5, 5) && hit("INDIRECT(\"A\"&1)", 5, 5) && !hit("1.5E3+TRUE", 0, 0));
    }

    #[test]
    fn formulas_move_and_change_their_form() {
        assert_eq!(shifted("A1*$B$2+SUM(C$1:D3)+LOG10(E5)&\"A1\"", 2, 1).unwrap(), "B3*$B$2+SUM(D$1:E5)+LOG10(F7)&\"A1\"");
        assert_eq!(shifted("A1", -1, 0), None);
        for (x, o) in [
            ("SUM(A1:B2,C3)", "of:=SUM([.A1:.B2];[.C3])"),
            ("IF('My, Sheet'!$A$1>1,\"a,b;[.A1]\",Data!B2:C3)", "of:=IF([$'My, Sheet'.$A$1]>1;\"a,b;[.A1]\";[$Data.B2:.C3])"),
            ("SUM({1,2;3,4})", "of:=SUM({1;2|3;4})"),
            ("SUM(B:B)", "of:=SUM([.B:.B])"),
        ] {
            assert_eq!(to_odf(x), o);
            assert_eq!(from_odf(o), x);
        }
        assert_eq!(check("sum(A1)+XLOOKUP(1,A:A,B:B)&\"sum(\"").unwrap(), "SUM(A1)+_xlfn.XLOOKUP(1,A:A,B:B)&\"sum(\"");
        for bad in ["", "SUM(A1", "A1)", "\"a", "FILTER(A1:A3,B1:B3)"] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
