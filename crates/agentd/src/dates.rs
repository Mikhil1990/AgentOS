//! A date in the form that a field of a web page wants (D101). A field that wants `Jan 31, 2000` shows
//! `31/01/2000` too, but does not take it.

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

#[derive(Debug, PartialEq)]
pub enum Fit {
    /// The date, as the field wants it.
    Written(String),
    /// 03/04/2000 can be March or April.
    Unclear,
    /// No date, or no field for one: the text stays as it is.
    No,
}

/// `format` is a pattern (`MMM d, yyyy`, `TT.MM.JJJJ`) or an example (`e.g. Dec 31, 2026`).
pub fn fit(text: &str, format: &str) -> Fit {
    let Some(p) = pattern(format) else { return Fit::No };
    match read(text) {
        Some(Read::Date(y, m, d)) => write(&p, y, m, d).map_or(Fit::No, Fit::Written),
        Some(Read::Unclear) => Fit::Unclear,
        None => Fit::No,
    }
}

/// Is this a pattern of a date, and nothing else?
pub fn is_pattern(format: &str) -> bool {
    format.len() < 40 && pattern(format).is_some()
}

/// Letters and what is between them: runs of the same kind.
fn runs(t: &str) -> Vec<String> {
    let kind = |c: char| if c.is_ascii_digit() { 1 } else if c.is_alphabetic() { 2 } else { 3 };
    let mut l: Vec<String> = Vec::new();
    for c in t.chars() {
        match l.last_mut() {
            Some(r) if r.chars().next().is_some_and(|f| kind(f) == kind(c)) => r.push(c),
            _ => l.push(c.to_string()),
        }
    }
    l
}

/// The pattern in y, M and d.
fn pattern(format: &str) -> Option<Vec<String>> {
    let t = format.trim();
    let lower = t.to_lowercase();
    let t = ["e.g.", "example:", "z.b.", "ex."].iter().find(|x| lower.starts_with(**x)).map_or(t, |x| t.get(x.len()..).unwrap_or("").trim());
    if t.contains(|c: char| c.is_ascii_digit()) {
        return of_example(t);
    }
    let mut l = runs(t);
    // German and French name the parts with other letters.
    let words: Vec<String> = l.iter().map(|r| r.to_lowercase()).collect();
    let only = |r: &str, c: char| r.chars().all(|x| x == c);
    let german = words.iter().any(|r| only(r, 't'));
    let french = words.iter().any(|r| only(r, 'a'));
    let one = |r: &str| -> Option<char> {
        Some(match r.chars().next()? {
            c if !only(r, c) => return None,
            'y' | 'u' => 'y',
            'j' if german => 'y',
            'a' => 'y',
            'm' => 'M',
            'd' => 'd',
            't' if german => 'd',
            'j' if french => 'd',
            _ => return None,
        })
    };
    let mut seen = String::new();
    for (r, w) in l.iter_mut().zip(&words) {
        if w.starts_with(|c: char| c.is_alphabetic()) {
            let c = one(w)?;
            seen.push(c);
            *r = c.to_string().repeat(w.chars().count());
        }
    }
    let mut s: Vec<char> = seen.chars().collect();
    s.sort();
    (s == ['M', 'd', 'y']).then_some(l)
}

/// The pattern of an example: `Dec 31, 2026`.
fn of_example(t: &str) -> Option<Vec<String>> {
    let mut l = runs(t);
    let long = l.iter().position(|r| r.len() == 4 && r.starts_with(|c: char| c.is_ascii_digit()))?;
    l[long] = "yyyy".into();
    let word = l.iter().position(|r| r != "yyyy" && month(r).is_some());
    let nums: Vec<usize> = (0..l.len()).filter(|i| l[*i].len() <= 2 && l[*i].parse::<u32>().is_ok()).collect();
    let put = |l: &mut Vec<String>, i: usize, c: &str| l[i] = c.repeat(l[i].len());
    match (word, nums[..].len()) {
        (Some(w), 1) => {
            l[w] = if l[w].len() > 3 { "MMMM" } else { "MMM" }.into();
            // `31` does not say whether the 5th is `5` or `05`; beside a name it is nearly always `5`.
            l[nums[0]] = if l[nums[0]].starts_with('0') { "dd" } else { "d" }.into();
        }
        (None, 2) => {
            let v = |i: usize| l[nums[i]].parse::<u32>().unwrap_or(0);
            // Which one is the day must be clear from the example, or from the year in front.
            let day = if long < nums[0] || v(1) > 12 { 1 } else if v(0) > 12 { 0 } else { return None };
            put(&mut l, nums[day], "d");
            put(&mut l, nums[1 - day], "M");
        }
        _ => return None,
    }
    let other = |r: &String| r.starts_with(|c: char| c.is_alphanumeric()) && !r.chars().all(|c| "yMd".contains(c));
    (!l.iter().any(other)).then_some(l)
}

/// A date in words or numbers as YYYY-MM-DD, when it is clear.
pub fn iso(text: &str) -> Option<String> {
    match read(text)? {
        Read::Date(y, m, d) => Some(format!("{y}-{m:02}-{d:02}")),
        Read::Unclear => None,
    }
}

enum Read {
    Date(u32, u32, u32),
    Unclear,
}

fn month(t: &str) -> Option<u32> {
    let t = t.to_lowercase();
    let whole = |m: &str| t.len() >= 3 && m.to_lowercase().starts_with(&t) || t == "sept" && m == "September";
    MONTHS.iter().position(|m| whole(m)).map(|i| i as u32 + 1)
}

fn read(t: &str) -> Option<Read> {
    let parts: Vec<String> = runs(t.trim()).into_iter().filter(|r| r.starts_with(char::is_alphanumeric)).filter(|r| !["st", "nd", "rd", "th", "of"].contains(&r.to_lowercase().as_str())).collect();
    let [a, b, c] = &parts[..] else { return None };
    let n = |x: &str| x.parse::<u32>().ok().filter(|_| x.len() <= 2);
    let year = |x: &str| x.parse::<u32>().ok().filter(|_| x.len() == 4);
    let real = |y: u32, m: u32, d: u32| {
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let last = match m { 2 => 28 + u32::from(leap), 4 | 6 | 9 | 11 => 30, _ => 31 };
        ((1..=12).contains(&m) && (1..=last).contains(&d)).then_some(Read::Date(y, m, d))
    };
    if let Some(y) = year(a) {
        return real(y, n(b).or_else(|| month(b))?, n(c)?);
    }
    let y = year(c)?;
    match (n(a), n(b), month(a), month(b)) {
        (Some(d), _, _, Some(m)) | (_, Some(d), Some(m), _) => real(y, m, d),
        (Some(x), Some(z), ..) if x == z || z > 12 => real(y, x, z),
        (Some(x), Some(z), ..) if x > 12 => real(y, z, x),
        (Some(x), Some(z), ..) if x > 0 && z > 0 => Some(Read::Unclear),
        _ => None,
    }
}

fn write(p: &[String], y: u32, m: u32, d: u32) -> Option<String> {
    let name = MONTHS.get(m as usize - 1)?;
    Some(p.iter().map(|r| match (r.chars().next(), r.len()) {
        (Some('y'), 2) => format!("{:02}", y % 100),
        (Some('y'), _) => y.to_string(),
        (Some('M'), 1) => m.to_string(),
        (Some('M'), 2) => format!("{m:02}"),
        (Some('M'), 3) => name[..3].to_string(),
        (Some('M'), _) => name.to_string(),
        (Some('d'), 1) => d.to_string(),
        (Some('d'), _) => format!("{d:02}"),
        _ => r.clone(),
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_written_as_the_field_wants_it() {
        for (t, f, w) in [
            ("31/01/2000", "MMM d, yyyy", "Jan 31, 2000"), ("2000-01-31", "MMM d, yyyy", "Jan 31, 2000"), ("31 January 2000", "dd/MM/yyyy", "31/01/2000"), ("31st of Jan 2000", "MM/DD/YYYY", "01/31/2000"),
            ("Jan 5, 2000", "TT.MM.JJJJ", "05.01.2000"), ("2000-01-05", "jj/mm/aaaa", "05/01/2000"), ("05.05.2000", "YYYY-MM-DD", "2000-05-05"), ("2024-02-29", "d. MMMM yyyy", "29. February 2024"),
            ("2000-01-05", "e.g. Dec 31, 2026", "Jan 5, 2000"), ("2000-01-05", "31/12/2026", "05/01/2000"), ("2000-01-05", "12/31/2026", "01/05/2000"), ("2000-01-05", "d/M/yy", "5/1/00"), ("2000-01-05", "2026-12-31", "2000-01-05"),
        ] {
            assert_eq!(fit(t, f), Fit::Written(w.into()), "{t} in {f}");
        }
        assert_eq!(fit("03/04/2000", "MMM d, yyyy"), Fit::Unclear);
        for (t, f) in [("at once", "dd/mm/yyyy"), ("2023-02-29", "dd/mm/yyyy"), ("2000-13-01", "dd/mm/yyyy"), ("31/01/2000", "Your answer"), ("31/01/2000", ""), ("31/01/2000", "MM/yyyy"), ("2000-01-31", "01/02/2026"), ("60 days", "MMM d, yyyy"), ("31/01/2000", "dd/mm/yyyy hh:mm")] {
            assert_eq!(fit(t, f), Fit::No, "{t} in {f}");
        }
    }
}
