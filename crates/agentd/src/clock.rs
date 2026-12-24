//! Local time as text. SQLite does the time zone work, so no date crate is needed.

use rusqlite::Connection;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Clock(Connection);

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Clock {
    pub fn new() -> Result<Clock, String> {
        Connection::open_in_memory().map(Clock).map_err(|e| e.to_string())
    }

    fn fmt(&self, f: &str, t: i64) -> String {
        self.0.query_row("select strftime(?1, ?2, 'unixepoch', 'localtime')", (f, t), |r| r.get(0)).unwrap_or_default()
    }

    /// `2026-12-13 10:42`
    pub fn minute(&self, t: i64) -> String {
        self.fmt("%Y-%m-%d %H:%M", t)
    }

    /// `2026-12-13T10:42:07`, for the trash.
    pub fn trash_date(&self, t: i64) -> String {
        self.fmt("%Y-%m-%dT%H:%M:%S", t)
    }

    /// `10:42`
    pub fn hm(&self, t: i64) -> String {
        self.fmt("%H:%M", t)
    }

    fn ask(&self, q: &str, v: &str) -> Option<String> {
        self.0.query_row(q, [v], |r| r.get(0)).ok().flatten()
    }

    /// `2026-12-28T10:00:00Z` or with `+05:30` as local time, `2026-12-28 15:30`.
    pub fn local(&self, iso: &str) -> Option<String> {
        self.ask("select strftime('%Y-%m-%d %H:%M', ?1, 'localtime')", iso)
    }

    /// Seconds since 1970 of a time with its zone.
    pub fn seconds(&self, iso: &str) -> Option<i64> {
        self.ask("select strftime('%s', ?1)", iso)?.parse().ok()
    }

    /// Of a local time, `2026-12-28 15:30`. `None` = there is no such time (31 February, or the
    /// hour that is left out when summer time starts).
    pub fn of_local(&self, v: &str) -> Option<i64> {
        let t = self.ask("select strftime('%s', ?1, 'utc')", v)?.parse().ok()?;
        (self.minute(t) == v).then_some(t)
    }

    /// The day `n` days later. `None` = `day` is not a day.
    pub fn day(&self, day: &str, n: i64) -> Option<String> {
        (self.ask("select strftime('%Y-%m-%d', ?1)", day)? == day).then(|| self.0.query_row("select strftime('%Y-%m-%d', ?1, ?2)", (day, format!("{n} days")), |r| r.get(0)).ok())?
    }

    /// `2026-12-28 Mon`, and what follows the day stays.
    pub fn named(&self, v: &str) -> String {
        let (day, rest) = v.split_at_checked(10).unwrap_or((v, ""));
        let w = self.ask("select strftime('%w', ?1)", day).and_then(|w| w.parse::<usize>().ok());
        w.map_or(v.to_string(), |w| format!("{day} {}{rest}", DAYS[w % 7]))
    }

    /// `2026-12-13 Sun 10:42 (Asia/Kolkata)`, the `time` line of 03.
    pub fn state_time(&self, t: i64) -> String {
        let day = DAYS[self.fmt("%w", t).parse::<usize>().unwrap_or(0) % 7];
        format!("{} {day} {} ({})", self.fmt("%Y-%m-%d", t), self.hm(t), zone())
    }
}

pub fn zone() -> String {
    // As the local times above: `TZ` counts more than the system's zone.
    if let Some(z) = std::env::var("TZ").ok().map(|z| z.trim_start_matches(':').to_string()).filter(|z| Path::new("/usr/share/zoneinfo").join(z).is_file()) {
        return z;
    }
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| p.to_string_lossy().split_once("zoneinfo/").map(|(_, z)| z.to_string()))
        .unwrap_or_else(|| "UTC".into())
}
