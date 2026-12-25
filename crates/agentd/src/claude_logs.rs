//! What Claude did before, for the local model only: in AgentOS (`history.db`) and in Claude Code
//! (`~/.claude/projects`, one JSON line for each step). Read line by line, without an index. Only what
//! the user and Claude wrote, and the names of the tools; no tool results, because they hold files.
//! Lines that look like a key or a password are left out before anything looks at them.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, UNIX_EPOCH};

use agentos_core::types::{Data, Ordered, Outcome, Scalar};
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde::de::{Deserializer, SeqAccess, Visitor};

use crate::actions::{Actions, Done, MAX_CHARS, MAX_ROWS, arg, blank, err, fold, plain};
use crate::clock::Clock;

/// A longer line is a picture or a file; it is not kept in memory.
const MAX_LINE: usize = 4_000_000;
const MAX_TIME: Duration = Duration::from_secs(20);
const LINES: usize = 50;
/// Of a long session: so many lines of its start, the rest of its end.
const HEAD: usize = 8;
const BEFORE: usize = 5;
const LEFT_OUT: &str = "[left out: looks like a key or a password]";
const HINT_NO_SESSION: &str = "There is no such session. Call claude.find and use its handle.";
/// Text that a program put into the user's message.
const NOT_TYPED: [&str; 12] = ["system-reminder", "ide_selection", "ide_opened_file", "ide_diagnostics", "local-command-stdout", "local-command-stderr", "local-command-caveat", "bash-stdout", "bash-stderr", "command-message", "task-notification", "cross-session-message"];

#[derive(Clone)]
pub struct Logs {
    /// The folder of Claude Code: one folder for each project, one file for each session.
    pub code: PathBuf,
    pub history: PathBuf,
}

#[derive(Clone, Copy, PartialEq)]
enum Who {
    User,
    Claude,
    Tool,
}

#[derive(Default)]
struct Session {
    title: String,
    folder: String,
    first: String,
    last: String,
    /// Lines that could not be read.
    broken: u32,
}

/// What goes on in a session, one after the other.
enum Part {
    Said(Who, String),
    At(String),
}

// ---------- one line of Claude Code ----------

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    r#type: Option<String>,
    is_meta: Option<bool>,
    is_sidechain: Option<bool>,
    is_compact_summary: Option<bool>,
    is_visible_in_transcript_only: Option<bool>,
    origin: Option<Origin>,
    timestamp: Option<String>,
    cwd: Option<String>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Origin {
    kind: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Message {
    content: Content,
}

/// One text, or a list of parts.
#[derive(Default)]
struct Content(Vec<Block>);

#[derive(Deserialize, Default)]
#[serde(default)]
struct Block {
    r#type: Option<String>,
    text: Option<String>,
    name: Option<String>,
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Content, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a text or a list")
            }
            fn visit_str<E>(self, s: &str) -> Result<Content, E> {
                Ok(Content(vec![Block { r#type: Some("text".into()), text: Some(s.into()), name: None }]))
            }
            fn visit_unit<E>(self) -> Result<Content, E> {
                Ok(Content::default())
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut s: A) -> Result<Content, A::Error> {
                let mut v = Vec::new();
                while let Some(b) = s.next_element()? {
                    v.push(b);
                }
                Ok(Content(v))
            }
        }
        d.deserialize_any(V)
    }
}

/// The next line without its end. `None` = the end of the file; `Some(false)` = it was too long.
fn next_line(r: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<Option<bool>> {
    line.clear();
    let (mut any, mut fits) = (false, true);
    loop {
        let b = r.fill_buf()?;
        if b.is_empty() {
            return Ok(any.then_some(fits));
        }
        any = true;
        let end = b.iter().position(|c| *c == b'\n');
        let part = &b[..end.unwrap_or(b.len())];
        fits &= line.len() + part.len() <= MAX_LINE;
        if fits {
            line.extend_from_slice(part);
        } else {
            *line = Vec::new();
        }
        let n = part.len() + usize::from(end.is_some());
        r.consume(n);
        if end.is_some() {
            return Ok(Some(fits));
        }
    }
}

/// The user's words without the blocks that a program added.
fn typed(text: &str) -> String {
    let mut t = text.to_string();
    for tag in NOT_TYPED {
        while let Some(a) = t.find(&format!("<{tag}")) {
            let end = format!("</{tag}>");
            let b = t[a..].find(&end).map_or(t.len(), |b| a + b + end.len());
            t.replace_range(a..b, "");
        }
    }
    t.trim().to_string()
}

fn code_session(path: &Path, stop: &dyn Fn() -> bool, each: &mut dyn FnMut(Part)) -> std::io::Result<Session> {
    let mut r = BufReader::with_capacity(1 << 16, File::options().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?);
    let (mut s, mut own, mut line) = (Session::default(), false, Vec::new());
    while let Some(fits) = next_line(&mut r, &mut line)? {
        if stop() {
            break;
        }
        if line.iter().all(u8::is_ascii_whitespace) && fits {
            continue;
        }
        let e: Entry = match serde_json::from_slice(&line) {
            Ok(e) if fits => e,
            _ => {
                // The last line of a session that runs now may be half written.
                s.broken += u32::from(!r.fill_buf()?.is_empty() || !fits);
                continue;
            }
        };
        match e.r#type.as_deref() {
            Some("custom-title") => (s.title, own) = (e.custom_title.unwrap_or_default(), true),
            Some("ai-title") if !own => s.title = e.ai_title.unwrap_or_default(),
            Some(k @ ("user" | "assistant")) => {
                let on = |b: Option<bool>| b == Some(true);
                let other = k == "user" && e.origin.and_then(|o| o.kind).is_some_and(|k| k != "human");
                if on(e.is_meta) || on(e.is_sidechain) || on(e.is_compact_summary) || on(e.is_visible_in_transcript_only) || other {
                    continue;
                }
                if let Some(t) = e.timestamp {
                    if s.first.is_empty() {
                        s.first = t.clone();
                    }
                    s.last = t.clone();
                    each(Part::At(t));
                }
                if s.folder.is_empty() {
                    s.folder = e.cwd.unwrap_or_default();
                }
                for b in e.message.unwrap_or_default().content.0 {
                    match (k, b.r#type.as_deref(), b.text, b.name) {
                        ("user", Some("text"), Some(t), _) => {
                            let t = typed(&t);
                            if !t.is_empty() && !t.starts_with("[Request interrupted") {
                                each(Part::Said(Who::User, t));
                            }
                        }
                        ("assistant", Some("text"), Some(t), _) if !t.trim().is_empty() => each(Part::Said(Who::Claude, t.trim().into())),
                        ("assistant", Some("tool_use"), _, Some(n)) => each(Part::Said(Who::Tool, n)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(s)
}

// ---------- one request in AgentOS ----------

fn history(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(Duration::from_secs(5))?;
    Ok(c)
}

fn own_session(c: &Connection, id: i64, each: &mut dyn FnMut(Part)) -> rusqlite::Result<Session> {
    let when = "strftime('%Y-%m-%dT%H:%M:%SZ', started_ms / 1000, 'unixepoch')";
    let (at, request, answer, end): (String, String, Option<String>, Option<String>) =
        c.query_row(&format!("select {when}, request, answer, coalesce(error, end_kind) from requests where id = ?1 and teacher is not null"), [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    each(Part::At(at.clone()));
    each(Part::Said(Who::User, request));
    let mut q = c.prepare("select c.action, q.text, q.answer from calls c join turns t on t.id = c.turn_id left join questions q on q.call_id = c.id where t.request_id = ?1 order by c.id")?;
    let mut rows = q.query([id])?;
    while let Some(r) = rows.next()? {
        let (action, asked, said): (String, Option<String>, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        match asked {
            Some(a) => {
                each(Part::Said(Who::Claude, a));
                if let Some(s) = said.filter(|s| !s.is_empty()) {
                    each(Part::Said(Who::User, s));
                }
            }
            None if ["reply", "ask"].contains(&action.as_str()) => {}
            None => each(Part::Said(Who::Tool, action)),
        }
    }
    each(Part::Said(Who::Claude, answer.filter(|a| !a.is_empty()).unwrap_or_else(|| format!("(no answer: {})", end.unwrap_or_else(|| "it runs now".into())))));
    Ok(Session { folder: String::new(), title: String::new(), first: at.clone(), last: at, broken: 0 })
}

// ---------- keys and passwords ----------

/// Goes over the lines of one text. A key block and a value below its name reach over more than one line.
#[derive(Default)]
struct Sieve {
    block: bool,
    value_next: bool,
}

impl Sieve {
    fn keeps(&mut self, line: &str) -> bool {
        if line.contains("-----BEGIN") {
            self.block = !line.contains("-----END");
            return false;
        }
        if self.block {
            self.block = !line.contains("-----END");
            return false;
        }
        if line.trim().is_empty() {
            return true;
        }
        let below = std::mem::take(&mut self.value_next);
        let l = line.to_lowercase();
        if names_secret(&l) && l.trim_end_matches(|c: char| c.is_whitespace() || "*`_".contains(c)).ends_with([':', '=']) || (below && line.trim().starts_with("```")) {
            self.value_next = true;
            return false;
        }
        !below && !secret(line, &l)
    }
}

const STRONG: [&str; 18] = ["password", "passwd", "passwort", "kennwort", "passphrase", "pass phrase", "passcode", "pwd", "secret", "api key", "api-key", "api_key", "apikey", "access key", "access_key", "credential", "verification code", "recovery code"];
/// Starts of keys that say what they are.
const KEYS: [&str; 25] = [
    "sk-", "sk_live", "sk_test", "rk_live", "pk_live", "whsec_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", "glpat-", "AKIA", "ASIA", "AIza", "ya29.", "xoxb-", "xoxp-", "xoxa-", "xapp-", "hf_", "rpa_", "npm_", "pypi-",
];

fn names_secret(l: &str) -> bool {
    STRONG.iter().any(|w| l.contains(w)) || words(l).any(|w| ["pin", "otp", "token", "tokens", "login"].contains(&w))
}

fn words(l: &str) -> impl Iterator<Item = &str> {
    l.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

/// Letters and digits in one word.
fn mixed(w: &str, min: usize) -> bool {
    w.chars().count() >= min && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(char::is_alphabetic)
}

/// `line` and the same in small letters. Wrong alarms are fine here; a key that gets through is not.
fn secret(line: &str, l: &str) -> bool {
    let value = |w: &str| w.len() >= 12 && w.bytes().all(|b| b.is_ascii_graphic());
    let key = |c: char| c.is_whitespace() || "\"'`<>(){}[],;=:|&?*“”‘’".contains(c);
    for t in line.split(key) {
        if KEYS.iter().any(|k| t.starts_with(k) && value(t)) || (t.starts_with("eyJ") && t.len() > 20) || random(t) {
            return true;
        }
    }
    // user:password@host
    if l.split_whitespace().any(|w| w.split_once("://").is_some_and(|(_, r)| r.split('/').next().unwrap_or("").split_once('@').is_some_and(|(u, _)| u.contains(':')))) {
        return true;
    }
    if l.contains("bearer ") && l.split("bearer ").nth(1).and_then(|r| r.split_whitespace().next()).is_some_and(|w| w.len() >= 12) {
        return true;
    }
    if STRONG.iter().any(|w| near_value(l, w)) {
        return true;
    }
    // Everyday words of this work: only with something that looks like the value.
    let has = |w: &[&str]| words(l).any(|x| w.contains(&x));
    (has(&["pin", "otp"]) && words(l).any(|w| (3..=8).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit())))
        || (has(&["token", "tokens", "login"]) && l.split(key).any(|w| words(w).any(|w| mixed(w, 8))))
        || ["token", "login"].iter().any(|w| l.match_indices(w).any(|(i, _)| l[i + w.len()..].trim_start_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == ' ').starts_with([':', '=']) && l[i + w.len()..].len() > 6))
}

/// Does a value stand by this word?
fn near_value(l: &str, word: &str) -> bool {
    l.match_indices(word).any(|(i, _)| {
        let after: String = l[i + word.len()..].chars().take(60).collect();
        let before: String = l[..i].chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
        let says = |t: &str| words(t).any(|w| ["is", "was", "to", "as", "use", "are", "ist", "hai"].contains(&w));
        after.contains([':', '=', '|', '"', '`', '“', '\'']) || says(&after) || says(&before)
    }) || (l.contains(word) && words(l).any(|w| mixed(w, 5)))
}

/// Made by a machine: long, and letters and digits change all the time.
fn random(t: &str) -> bool {
    let kind = |c: char| if c.is_ascii_lowercase() { 0 } else if c.is_ascii_uppercase() { 1 } else if c.is_ascii_digit() { 2 } else { 3 };
    if t.len() >= 32 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    let run = |s: &str| s.len() >= 16 && [0, 1, 2].iter().all(|k| s.chars().any(|c| kind(c) == *k));
    if t.split(|c: char| !c.is_ascii_alphanumeric()).any(run) {
        return true;
    }
    let k: Vec<u8> = t.chars().filter(char::is_ascii).map(kind).collect();
    let changes = k.windows(2).filter(|w| w[0] != w[1]).count();
    t.len() >= 28 && !t.contains("//") && k.contains(&2) && k.contains(&1) && k.contains(&0) && changes * 100 >= t.len() * 38
}

// ---------- a session as lines ----------

/// Makes the lines that the model may see: `User:`, `Claude:`, `Tools:` and the days.
struct Writer<'a> {
    clock: &'a Clock,
    hour: String,
    day: String,
    tools: Vec<(String, u32)>,
    out: &'a mut dyn FnMut(&str),
}

impl Writer<'_> {
    fn tools(&mut self) {
        if !self.tools.is_empty() {
            let t = std::mem::take(&mut self.tools).into_iter().map(|(n, k)| if k > 1 { format!("{n} ({k} times)") } else { n }).collect::<Vec<_>>().join(", ");
            (self.out)(&cut(&format!("Tools: {t}")));
        }
    }

    fn part(&mut self, p: Part) {
        match p {
            Part::At(t) => {
                // The time zone work only once an hour.
                if t.get(..13).is_none_or(|h| h != self.hour) {
                    self.hour = t.chars().take(13).collect();
                    let day = self.clock.local(&t).map(|d| self.clock.named(d.get(..10).unwrap_or(&d))).unwrap_or_default();
                    if !day.is_empty() && day != self.day {
                        self.tools();
                        (self.out)(&format!("-- {day} --"));
                        self.day = day;
                    }
                }
            }
            Part::Said(Who::Tool, n) => {
                let n = n.chars().filter(|c| !c.is_control()).take(60).collect::<String>();
                if let Some((_, k)) = self.tools.iter_mut().find(|(t, _)| *t == n) {
                    *k += 1;
                } else if self.tools.len() < 12 && clean(&n) == n {
                    self.tools.push((n, 1));
                }
            }
            Part::Said(who, t) => {
                self.tools();
                let mut sieve = Sieve::default();
                let (mut name, mut left) = (if who == Who::User { "User: " } else { "Claude: " }, false);
                for l in t.lines() {
                    if l.trim().is_empty() {
                        sieve.keeps(l);
                        continue;
                    }
                    let keeps = sieve.keeps(l);
                    if !keeps && std::mem::replace(&mut left, true) {
                        continue;
                    }
                    left = !keeps;
                    let l = format!("{name}{}", if keeps { l.trim_end() } else { LEFT_OUT });
                    fold(&l).lines().for_each(&mut *self.out);
                    name = "";
                }
            }
        }
    }
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

/// A title or a folder.
fn clean(t: &str) -> String {
    let t = t.lines().next().unwrap_or("").trim();
    if Sieve::default().keeps(t) { cut(t) } else { LEFT_OUT.into() }
}

fn text(k: &str, v: impl Into<String>) -> (String, Scalar) {
    (k.to_string(), Scalar::Text(v.into()))
}

/// The words of a search. `reports` also finds `report`.
fn wanted(q: &str) -> Vec<String> {
    let all: Vec<String> = words(&q.to_lowercase()).map(|w| if w.len() > 4 && !w.ends_with("ss") { w.trim_end_matches('s').to_string() } else { w.to_string() }).collect();
    // Said of every session, or of none.
    let small = ["claude", "session", "chat", "log", "the", "a", "an", "and", "or", "of", "in", "on", "for", "to", "with", "about", "my", "what", "did", "do"];
    let some: Vec<String> = all.iter().filter(|w| !small.contains(&w.as_str())).cloned().collect();
    let mut w = if some.is_empty() { Vec::new() } else { some };
    w.sort();
    w.dedup();
    w.truncate(12);
    w
}

/// Which of the words stand in the line, one bit each.
fn hits(line: &str, words: &[String]) -> u32 {
    if words.is_empty() {
        return 0;
    }
    let l = line.to_lowercase();
    words.iter().enumerate().filter(|(_, w)| l.contains(w.as_str())).fold(0, |m, (i, _)| m | 1 << i)
}

/// Where a session is.
#[derive(Clone)]
enum At {
    Own(i64),
    Code(PathBuf),
}

struct Found {
    at: At,
    s: Session,
    all: u32,
    best: (u32, String),
    time: i64,
}

impl Actions {
    /// Runs over the lines of a session.
    fn session(&self, logs: &Logs, at: &At, stop: &dyn Fn() -> bool, out: &mut dyn FnMut(&str)) -> Option<Session> {
        let mut first = String::new();
        let mut w = Writer { clock: &self.clock, hour: String::new(), day: String::new(), tools: Vec::new(), out };
        let mut each = |p: Part| {
            if let (true, Part::Said(Who::User, t)) = (first.is_empty(), &p) {
                first = t.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
            }
            w.part(p);
        };
        let mut s = match at {
            At::Own(id) => own_session(&history(&logs.history).ok()?, *id, &mut each).ok()?,
            At::Code(p) => code_session(p, stop, &mut each).ok()?,
        };
        w.tools();
        if s.title.trim().is_empty() {
            s.title = first;
        }
        s.title = clean(&s.title);
        s.folder = if s.folder.is_empty() { String::new() } else { clean(&self.shown(Path::new(&s.folder), true)) };
        Some(s)
    }

    /// The sessions since a time, the newest first.
    fn sessions(&self, logs: &Logs, since: i64) -> Vec<(i64, At)> {
        let mut v: Vec<(i64, At)> = history(&logs.history)
            .and_then(|c| c.prepare("select started_ms / 1000, id from requests where teacher is not null and started_ms / 1000 >= ?1")?.query_map([since], |r| Ok((r.get(0)?, At::Own(r.get(1)?))))?.collect())
            .unwrap_or_default();
        let real = |p: &Path, dir: bool| fs::symlink_metadata(p).ok().filter(|m| if dir { m.is_dir() } else { m.is_file() });
        for project in fs::read_dir(&logs.code).into_iter().flatten().flatten().filter(|p| real(&p.path(), true).is_some()) {
            for f in fs::read_dir(project.path()).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "jsonl")) {
                let Some(m) = real(&f, false) else { continue };
                let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
                if t >= since {
                    v.push((t, At::Code(f)));
                }
            }
        }
        v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        v
    }

    fn log_row(&self, f: &Found, more: Vec<(String, Scalar)>) -> Ordered<Scalar> {
        let (key, place) = match &f.at {
            At::Own(id) => (format!("own\n{id}"), "AgentOS"),
            At::Code(p) => (format!("code\n{}", p.display()), "Claude Code"),
        };
        let date = |t: &str| self.clock.local(t).map(|d| self.clock.named(&d)).unwrap_or_default();
        let mut r = vec![text("h", self.handle_for('j', &key)), text("title", f.s.title.clone()), text("in", place)];
        if !f.s.folder.is_empty() {
            r.push(text("folder", f.s.folder.clone()));
        }
        let (a, b) = (date(&f.s.first), date(&f.s.last));
        if a.get(..10) != b.get(..10) {
            r.push(text("started", a));
        }
        r.push(text("last", b));
        r.extend(more);
        Ordered(r)
    }

    pub fn claude_find(&self, args: &[(String, String)]) -> Done {
        let Some(logs) = &self.logs else { return plain(err("unavailable", None)) };
        let words = wanted(arg(args, "query").unwrap_or(""));
        let limit = arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS);
        let today = self.clock.minute(crate::clock::now()).get(..10).unwrap_or("").to_string();
        let from = |days: i64| self.clock.day(&today, -days).and_then(|d| self.clock.of_local(&format!("{d} 00:00"))).unwrap_or(0);
        let since = match arg(args, "since") {
            Some("today") => from(0),
            Some("week") => from(7),
            _ => 0,
        };
        let begin = Instant::now();
        let stop = || self.cancel.load(Ordering::Relaxed) || begin.elapsed() > MAX_TIME;
        let (mut all, mut found, mut looked, mut broken): (_, Vec<Found>, usize, u32) = (self.sessions(logs, since), Vec::new(), 0, 0);
        let mut older = false;
        loop {
            for (time, at) in &all[looked..] {
                if stop() || (words.is_empty() && found.len() == limit) {
                    break;
                }
                let (mut mask, mut best, mut said) = (0, (0, String::new()), false);
                let s = self.session(logs, at, &stop, &mut |l| {
                    said = true;
                    let h = hits(l, &words);
                    mask |= h;
                    if h.count_ones() > best.0 {
                        best = (h.count_ones(), l.trim().to_string());
                    }
                });
                looked += 1;
                let Some(s) = s.filter(|_| said) else { continue };
                broken += s.broken;
                mask |= hits(&format!("{} {}", s.title, s.folder), &words);
                if mask != 0 || words.is_empty() {
                    found.push(Found { at: at.clone(), s, all: mask.count_ones(), best, time: *time });
                }
            }
            // The model often looks only into the last week, also when the user did not say so.
            if older || since == 0 || words.is_empty() || stop() || found.iter().any(|f| f.all as usize == words.len()) {
                break;
            }
            older = true;
            // The newest come first, so those that were looked at stay in front.
            let more = self.sessions(logs, 0).into_iter().filter(|(t, _)| *t < since);
            all.extend(more);
        }
        if self.cancel.load(Ordering::Relaxed) {
            return plain(err("unavailable", Some("The user stopped it.")));
        }
        let most = found.iter().map(|f| f.all).max().unwrap_or(0);
        found.retain(|f| f.all == most);
        let mut hint = Vec::new();
        if older && found.iter().any(|f| f.time < since) {
            hint.push("Nothing in the time you gave has all the words, so older sessions were searched too. See the dates.".into());
        }
        if looked < all.len() && !words.is_empty() {
            hint.push(format!("Only the newest {looked} of {} sessions were looked through, because it took too long.", all.len()));
        }
        if found.is_empty() {
            hint.push(if words.is_empty() { "There is no session with Claude in this time. Use since=any, or tell the user.".into() } else { "No session with Claude has any of these words. Use other words or since=any, or tell the user. Chats of the Claude app and website are not here.".into() });
            return plain(err("not_found", Some(&hint.join(" "))));
        }
        if (most as usize) < words.len() {
            hint.push("No session has all the words. These have the most of them.".into());
        }
        if broken > 0 {
            hint.push(format!("{broken} lines of the logs could not be read, so something may be missing."));
        }
        found.sort_by_key(|f| std::cmp::Reverse((f.best.0, f.time)));
        let more = if words.is_empty() { all.len() - looked } else { found.len().saturating_sub(limit) };
        found.truncate(limit);
        let rows = found.iter().map(|f| self.log_row(f, if f.best.1.is_empty() { Vec::new() } else { vec![text("text", f.best.1.clone())] })).collect();
        plain(Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), hint: (!hint.is_empty()).then(|| hint.join(" ")), ..blank(true) })
    }

    pub fn claude_get(&self, args: &[(String, String)]) -> Done {
        let Some(logs) = &self.logs else { return plain(err("unavailable", None)) };
        let at = match self.key_of('j', arg(args, "session").unwrap_or("")).as_deref().and_then(|k| k.split_once('\n')) {
            Some(("own", id)) => At::Own(id.parse().unwrap_or(0)),
            Some((_, p)) => At::Code(p.into()),
            None => return plain(err("not_found", Some(HINT_NO_SESSION))),
        };
        let begin = Instant::now();
        let stop = || self.cancel.load(Ordering::Relaxed) || begin.elapsed() > MAX_TIME;
        // First the number of lines and the place, then only the lines that are shown.
        let find = wanted(arg(args, "match").unwrap_or(""));
        let (mut n, mut best, mut places) = (0usize, 0, Vec::new());
        let Some(s) = self.session(logs, &at, &stop, &mut |l| {
            n += 1;
            let h = hits(l, &find).count_ones();
            if h > best {
                (best, places) = (h, Vec::new());
            }
            if h > 0 && h == best && places.len() < 200 {
                places.push(n);
            }
        }) else {
            return plain(err("not_found", Some(HINT_NO_SESSION)));
        };
        if self.cancel.load(Ordering::Relaxed) {
            return plain(err("unavailable", Some("The user stopped it.")));
        }
        if !find.is_empty() && places.is_empty() {
            return plain(err("not_found", Some("No line of the session has any of these words. Read it without match, or use other words.")));
        }
        let start = arg(args, "start").and_then(|s| s.parse::<usize>().ok()).map(|s| s.clamp(1, n.max(1)));
        // `start` with `match` goes on to the next place.
        let place = places.iter().find(|p| start.is_none_or(|s| **p >= s)).or(places.last()).copied();
        let from = place.map(|p| p.saturating_sub(BEFORE).max(1)).or(start);
        // A long session: what was asked, and how it ended.
        let (head, from) = match from {
            Some(f) => (0, f),
            None if n > LINES => (HEAD, n + 1 - (LINES - HEAD)),
            None => (0, 1),
        };
        let (mut i, mut shown) = (0, Vec::new());
        self.session(logs, &at, &stop, &mut |l| {
            i += 1;
            if i <= head || (i >= from && i < from + LINES - head) {
                if i == from && head > 0 {
                    shown.push(format!("[lines {} to {} are not shown]", head + 1, from - 1));
                }
                shown.push(l.to_string());
            }
        });
        let last = (from + LINES - head - 1).min(n);
        let mut hint = Vec::new();
        if head > 0 {
            hint.push("This is the start and the end. Use match with a word, or start with a line number, for the rest.".to_string());
        }
        if place.is_some() && best < find.len() as u32 {
            hint.push("No line has all the words. This is the place with the most of them.".into());
        }
        let next: Vec<String> = places.iter().filter(|p| **p > last).take(5).map(ToString::to_string).collect();
        if !next.is_empty() {
            hint.push(format!("The words are also in line {}.", next.join(", ")));
        }
        if shown.iter().any(|l| l.contains(LEFT_OUT)) {
            hint.push("Lines that look like a key or a password are left out. If the answer is not here, it may stand in one of those: say so.".into());
        }
        if s.broken > 0 {
            hint.push(format!("{} lines of this log could not be read, so something may be missing.", s.broken));
        }
        if begin.elapsed() > MAX_TIME {
            hint.push("It took too long, so the end is missing.".into());
        }
        let f = Found { at, s, all: 0, best: (0, String::new()), time: 0 };
        let row = self.log_row(&f, vec![text("lines", format!("{from} to {last} of {n}"))]);
        let more = n - last;
        plain(Outcome { data: Some(Data::Rows(vec![row])), text: Some(shown.join("\n")), more: (more > 0).then_some(more as u32), hint: (!hint.is_empty()).then(|| hint.join(" ")), ..blank(true) })
    }
}

#[cfg(test)]
pub fn keeps_line(l: &str) -> bool {
    Sieve::default().keeps(l)
}
