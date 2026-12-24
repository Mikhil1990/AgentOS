//! Local time as text. SQLite does the time zone work, so no date crate is needed.

use rusqlite::Connection;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Clock(Connection);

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

    /// `2026-12-13 Sun 10:42 (Asia/Kolkata)`, the `time` line of 03.
    pub fn state_time(&self, t: i64) -> String {
        let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][self.fmt("%w", t).parse::<usize>().unwrap_or(0) % 7];
        format!("{} {day} {} ({})", self.fmt("%Y-%m-%d", t), self.hm(t), zone())
    }
}

pub fn zone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| p.to_string_lossy().split_once("zoneinfo/").map(|(_, z)| z.to_string()))
        .unwrap_or_else(|| "UTC".into())
}
