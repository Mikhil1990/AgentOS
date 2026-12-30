//! Times in words. The local time zone comes from the C library, so no crate for it is needed.

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Year, day of the year, month (0 to 11), day of the month.
fn date(t: i64) -> (i32, i32, i32, i32) {
    // SAFETY: both pointers lead to valid values of this function.
    let d = unsafe {
        let mut d: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut d);
        d
    };
    (d.tm_year + 1900, d.tm_yday, d.tm_mon, d.tm_mday)
}

/// The hour of the clock, and the day in words: "Sunday, 27 December".
pub fn today() -> (i32, String) {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let t = now();
    // SAFETY: both pointers lead to valid values of this function.
    let d = unsafe {
        let mut d: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut d);
        d
    };
    (d.tm_hour, format!("{}, {} {}", DAYS[d.tm_wday.clamp(0, 6) as usize], d.tm_mday, MONTHS[d.tm_mon.clamp(0, 11) as usize]))
}

/// Seconds in words: "38 s", "2 min 10 s".
pub fn span(s: f64) -> String {
    let n = s.max(0.0).round() as i64;
    match n {
        0..60 => format!("{n} s"),
        60..3600 => format!("{} min {} s", n / 60, n % 60),
        _ => format!("{} h {} min", n / 3600, n % 3600 / 60),
    }
}

/// The heading of a day in the list of requests.
pub fn day(t: i64) -> String {
    day_at(t, now())
}

fn day_at(t: i64, now: i64) -> String {
    let (d, today) = (date(t), date(now));
    let month = MONTHS[d.2.clamp(0, 11) as usize];
    match () {
        _ if d == today => "Today".into(),
        _ if d == date(now - 86_400) => "Yesterday".into(),
        _ if d.0 == today.0 => format!("{} {month}", d.3),
        _ => format!("{} {month} {}", d.3, d.0),
    }
}

/// How long ago, in words.
pub fn ago(t: i64) -> String {
    let (n, unit) = match (now() - t).max(0) {
        0..60 => return "Just now".into(),
        s @ 60..3600 => (s / 60, "minute"),
        s @ 3600..86_400 => (s / 3600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}
