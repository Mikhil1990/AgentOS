//! The reading actions on the real computer, with the result shapes of 02 and 06. The changing
//! ones are in `changes.rs`.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

use agentos_core::format::{fmt_size, is_type};
use agentos_core::render::json_str;
use agentos_core::types::{Data, Ordered, Outcome, Scalar};

use crate::clock::{self, Clock};
use crate::convert::{Converters, Doc, MAX_DOC};
use crate::guard::{Guard, Refused, holds_private_key};

/// The actions that work now, by name. The list never changes during a run, so the server can reuse
/// the part of the prompt that holds it.
const READS: [&str; 10] = ["ask", "files.find", "files.get", "files.read", "processes.find", "reply", "sheets.get", "suggest", "system.get", "tools.find"];
const ALL: [&str; 26] = [
    "ask", "docs.create", "docs.edit", "docs.export", "docs.set", "docs.write", "files.compress", "files.copy", "files.create", "files.delete", "files.edit", "files.extract", "files.find", "files.get", "files.move", "files.read", "files.write",
    "processes.find", "reply", "sheets.get", "sheets.set", "suggest", "system.get", "tools.find", "undo.apply", "undo.find",
];

/// They open office files, so they need the converters.
const OFFICE: [&str; 6] = ["docs.edit", "docs.export", "docs.set", "docs.write", "sheets.get", "sheets.set"];

/// `office`: the converters are there.
pub fn offered(changes: bool, office: bool) -> Vec<&'static str> {
    let all: &[&'static str] = if changes { &ALL } else { &READS };
    all.iter().copied().filter(|a| office || !OFFICE.contains(a)).collect()
}

/// Needs the user's yes.
pub fn is_change(action: &str) -> bool {
    ALL.contains(&action) && !READS.contains(&action) && action != "undo.find"
}

/// Arguments that name a file or folder (01).
const PATHS: [&str; 5] = ["file", "folder", "path", "source", "dest"];

pub const MAX_ROWS: usize = 10;
const MAX_LINES: usize = 50;
pub const MAX_CHARS: usize = 160;
const MAX_FILE: u64 = 2_000_000;
const MAX_VISITED: usize = 300_000;
const MAX_WALK: Duration = Duration::from_secs(5);
const MAX_RECORDED_ROWS: usize = 500;

const HINT_OUTSIDE: &str = "This is not in a folder you may read. If you guessed the path, call files.find with only its name as query. Else tell the user.";
const HINT_SECRET: &str = "This may hold a secret, so the assistant may not read it. Tell the user.";
const HINT_BINARY: &str = "This is not a text file, a PDF, or a Word, Excel or LibreOffice document. Tell the user.";
const HINT_NO_OFFICE: &str = "PDF and office files cannot be read, because the converters are not installed. Tell the user.";
const HINT_TOOLS: &str = "There are no other tools yet. Use a listed tool, or tell the user it is not possible yet.";

/// What the model sees, and the full result for the record.
pub struct Done {
    pub shown: Outcome,
    pub full: String,
    /// `allow` or why the policy refused.
    pub policy: &'static str,
}

#[derive(Clone)]
struct Entry {
    path: PathBuf,
    dir: bool,
    size: u64,
    modified: i64,
}

pub struct Actions {
    pub guard: Guard,
    skip: Vec<String>,
    pub clock: Clock,
    /// The desktop's trash.
    pub trash: PathBuf,
    /// Without them office files and PDF cannot be opened.
    pub office: Option<Converters>,
    /// Shared with the changes that run beside the model.
    handles: Arc<Mutex<Handles>>,
}

#[derive(Default)]
struct Handles {
    all: Vec<(String, String)>,
    next: HashMap<char, u32>,
}

pub fn blank(ok: bool) -> Outcome {
    Outcome { ok, error: None, changed: None, undo: None, data: None, text: None, more: None, approval: None, hint: None, for_action: None }
}

pub fn err(code: &str, hint: Option<&str>) -> Outcome {
    Outcome { error: Some(code.into()), hint: hint.map(str::to_string), ..blank(false) }
}

pub fn arg<'a>(args: &'a [(String, String)], k: &str) -> Option<&'a str> {
    args.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

pub fn plain(o: Outcome) -> Done {
    Done { shown: o, full: String::new(), policy: "allow" }
}

pub fn refused(r: Refused, what: &str) -> Done {
    match r {
        Refused::Outside | Refused::NoChange => Done { policy: "blocked: outside the allowed folders", ..plain(err("blocked", Some(HINT_OUTSIDE))) },
        Refused::Secret => Done { policy: "blocked: secret", ..plain(err("blocked", Some(HINT_SECRET))) },
        Refused::NotFound => not_found(what, "files"),
    }
}

pub fn not_found(what: &str, domain: &str) -> Done {
    plain(err("not_found", Some(&format!("No match for {what}. Try {domain}.find with fewer words, or ask the user."))))
}

impl Actions {
    pub fn new(guard: Guard, skip: &[String]) -> Result<Actions, String> {
        Ok(Actions { guard, skip: skip.to_vec(), clock: Clock::new()?, trash: crate::changes::trash_folder(), office: None, handles: Arc::default() })
    }

    /// For another thread: the same settings and the same handles.
    pub fn twin(&self) -> Result<Actions, String> {
        Ok(Actions { guard: self.guard.clone(), skip: self.skip.clone(), clock: Clock::new()?, trash: self.trash.clone(), office: self.office.as_ref().map(Converters::twin), handles: self.handles.clone() })
    }

    fn handles(&self) -> MutexGuard<'_, Handles> {
        self.handles.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn run(&mut self, action: &str, args: &[(String, String)]) -> Done {
        match action {
            "files.find" => self.files_find(args),
            "files.get" => self.files_get(args),
            "files.read" => self.files_read(args),
            "sheets.get" => self.sheets_get(args),
            "system.get" => self.system_get(arg(args, "what").unwrap_or("")),
            "processes.find" => self.processes_find(args),
            "tools.find" => plain(err("not_found", Some(HINT_TOOLS))),
            _ => plain(err("unknown_tool", Some(HINT_TOOLS))),
        }
    }

    fn handle_for(&mut self, prefix: char, key: &str) -> String {
        let mut l = self.handles();
        if let Some((h, _)) = l.all.iter().find(|(h, k)| k == key && h.starts_with(prefix)) {
            return h.clone();
        }
        let n = l.next.entry(prefix).or_insert(1);
        let h = format!("{prefix}{n}");
        *n += 1;
        l.all.push((h.clone(), key.to_string()));
        h
    }

    pub fn is_handle(&self, v: &str) -> bool {
        self.handles().all.iter().any(|(h, _)| h == v)
    }

    /// After a move the handles of the file, and of everything in a folder, name the new place.
    pub fn repoint(&self, from: &Path, to: &Path) {
        for (_, k) in self.handles().all.iter_mut().filter(|(h, _)| h.starts_with('f')) {
            if let Ok(rest) = Path::new(k).strip_prefix(from) {
                let new = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
                *k = new.to_string_lossy().into_owned();
            }
        }
    }

    pub fn resolve(&self, v: &str) -> PathBuf {
        match self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('f')) {
            Some((_, k)) => PathBuf::from(k),
            None => self.guard.expand(v),
        }
    }

    /// The arguments as a person reads them: the path in place of a handle.
    pub fn with_paths(&self, args: &[(String, String)]) -> Vec<(String, String)> {
        args.iter()
            .map(|(k, v)| match self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('f')) {
                Some((_, p)) if PATHS.contains(&k.as_str()) => (k.clone(), self.shown(Path::new(p), Path::new(p).is_dir())),
                _ => (k.clone(), v.clone()),
            })
            .collect()
    }

    /// `~/…` in the home folder, a trailing `/` for a folder.
    pub fn shown(&self, p: &Path, dir: bool) -> String {
        let s = match p.strip_prefix(&self.guard.home) {
            Ok(r) if r.as_os_str().is_empty() => "~".to_string(),
            Ok(r) => format!("~/{}", r.display()),
            Err(_) => p.display().to_string(),
        };
        let s: String = s.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
        if dir && !s.ends_with('/') { s + "/" } else { s }
    }

    // ---------- files ----------

    /// One entry; `None` for symlinks, secrets and special files.
    fn entry(&self, p: &Path) -> Option<Entry> {
        let name = p.file_name()?.to_string_lossy();
        let m = fs::symlink_metadata(p).ok()?;
        if self.guard.secret_name(&name) || !(m.is_dir() || m.is_file()) {
            return None;
        }
        let modified = m.modified().ok()?.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        Some(Entry { path: p.to_path_buf(), dir: m.is_dir(), size: m.len(), modified })
    }

    /// Everything below `base` that `keep` accepts. Never follows symlinks. The flag says that a limit cut it short.
    fn walk(&self, base: &Path, deep: bool, mut keep: impl FnMut(&Entry) -> bool) -> (Vec<Entry>, bool) {
        let (start, mut seen, mut out, mut todo) = (Instant::now(), 0usize, Vec::new(), vec![base.to_path_buf()]);
        while let Some(dir) = todo.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for item in rd.flatten() {
                seen += 1;
                if seen > MAX_VISITED || start.elapsed() > MAX_WALK {
                    return (out, true);
                }
                let Some(e) = self.entry(&item.path()) else { continue };
                if e.dir && deep && !self.skip.iter().any(|s| item.file_name().to_string_lossy() == *s) {
                    todo.push(e.path.clone());
                }
                if keep(&e) {
                    out.push(e);
                }
            }
        }
        (out, false)
    }

    /// Is there a refused file (not a hidden one) whose name has all the words?
    fn hides(&self, base: &Path, words: &[&str]) -> bool {
        let (start, mut todo) = (Instant::now(), vec![base.to_path_buf()]);
        while let Some(d) = todo.pop() {
            for item in fs::read_dir(&d).into_iter().flatten().flatten() {
                let name = item.file_name().to_string_lossy().to_lowercase();
                let secret = self.guard.secret_name(&name);
                if secret && !name.starts_with('.') && words.iter().all(|w| name.contains(w)) {
                    return true;
                }
                if start.elapsed() > MAX_WALK / 5 {
                    return false;
                }
                if !secret && item.file_type().is_ok_and(|t| t.is_dir()) && !self.skip.contains(&name) {
                    todo.push(item.path());
                }
            }
        }
        false
    }

    fn folder_size(&self, p: &Path) -> u64 {
        let (start, mut seen, mut sum, mut todo) = (Instant::now(), 0usize, 0u64, vec![p.to_path_buf()]);
        while let Some(d) = todo.pop() {
            for item in fs::read_dir(&d).into_iter().flatten().flatten() {
                seen += 1;
                if seen > MAX_VISITED || start.elapsed() > MAX_WALK / 5 {
                    return sum;
                }
                if let Ok(m) = item.metadata() {
                    if m.is_dir() { todo.push(item.path()) } else if m.is_file() { sum += m.len() }
                }
            }
        }
        sum
    }

    fn rows(&mut self, es: &[Entry]) -> Vec<Ordered<Scalar>> {
        es.iter()
            .map(|e| {
                let h = self.handle_for('f', &e.path.to_string_lossy());
                let time = self.clock.minute(e.modified);
                Ordered(vec![
                    ("h".into(), Scalar::Text(h)),
                    ("path".into(), Scalar::Text(self.shown(&e.path, e.dir))),
                    ("type".into(), Scalar::Text(if e.dir { "folder" } else { "file" }.into())),
                    ("size".into(), Scalar::Text(fmt_size(e.size))),
                    ("modified".into(), Scalar::Text(time.strip_suffix(" 00:00").unwrap_or(&time).to_string())),
                ])
            })
            .collect()
    }

    fn files_find(&mut self, args: &[(String, String)]) -> Done {
        let query = arg(args, "query").unwrap_or("*").to_lowercase();
        let words: Vec<&str> = query.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty()).collect();
        let all = words.is_empty();
        let folder = arg(args, "folder").map(|f| self.resolve(f));
        // The home folder itself stands for "all allowed folders".
        let (bases, top) = match &folder {
            Some(f) if f.canonicalize().ok().as_deref() != Some(self.guard.home.as_path()) => match self.guard.check(f) {
                Ok(p) if p.is_dir() => (vec![p], false),
                Ok(_) => return not_found("folder", "files"),
                Err(r) => return refused(r, "folder"),
            },
            _ => (self.guard.roots.clone(), true),
        };
        let kind = arg(args, "type").unwrap_or("any").to_string();
        // "Everything" lists one level (01). Asked for one type of file, or for the biggest or newest
        // files of the whole home folder, a person means the subfolders too.
        let ranked = top && matches!(arg(args, "sort"), Some("size" | "modified")) && kind == "any";
        let deep = !all || ranked || !matches!(kind.as_str(), "any" | "folder");
        let mut cut = false;
        let mut es: Vec<Entry> = Vec::new();
        if all && top && !deep {
            // "Everything in the home folder" is the allowed folders themselves.
            es.extend(bases.iter().filter_map(|b| self.entry(b)).filter(|e| is_type(&e.path.to_string_lossy(), e.dir, &kind)));
        } else {
            for b in &bases {
                let (found, c) = self.walk(b, deep, |e| {
                    let name = e.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                    words.iter().all(|w| name.contains(w)) && !(ranked && e.dir) && is_type(&e.path.to_string_lossy(), e.dir, &kind)
                });
                es.extend(found);
                cut |= c;
            }
        }
        es.sort_by(|a, b| a.path.cmp(&b.path));
        es.dedup_by(|a, b| a.path == b.path);
        let sort = arg(args, "sort").unwrap_or("modified");
        if sort == "size" {
            for e in es.iter_mut().filter(|e| e.dir).take(200) {
                e.size = self.folder_size(&e.path);
            }
        }
        match sort {
            "name" => {}
            "size" => es.sort_by(|a, b| b.size.cmp(&a.size)),
            _ => es.sort_by(|a, b| b.modified.cmp(&a.modified)),
        }
        // No order asked for: the nearest first. Else the newest files deep in one folder fill all
        // the rows, and the model speaks as if there were no others.
        if deep && arg(args, "sort").is_none() {
            es.sort_by_key(|e| bases.iter().find_map(|b| e.path.strip_prefix(b).ok()).map_or(0, |r| r.components().count()));
        }
        if es.is_empty() {
            // Say that it is blocked, not that it does not exist.
            if !all && bases.iter().any(|b| self.hides(b, &words)) {
                return refused(Refused::Secret, "query");
            }
            return not_found("query", "files");
        }
        let total = es.len();
        let limit = arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS);
        let full = record(&es, |e| format!("{}\t{}\t{}", self.shown(&e.path, e.dir), e.size, e.modified), cut);
        es.truncate(limit);
        for e in es.iter_mut().filter(|e| e.dir && sort != "size") {
            e.size = self.folder_size(&e.path);
        }
        let more = total - es.len();
        let rows = self.rows(&es);
        Done { shown: Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) }, full, policy: "allow" }
    }

    fn files_get(&mut self, args: &[(String, String)]) -> Done {
        let p = match self.guard.check(&self.resolve(arg(args, "file").unwrap_or(""))) {
            Ok(p) => p,
            Err(r) => return refused(r, "file"),
        };
        let Some(mut e) = self.entry(&p) else { return not_found("file", "files") };
        if e.dir {
            e.size = self.folder_size(&p);
        }
        let rows = self.rows(&[e]);
        plain(Outcome { data: Some(Data::Rows(rows)), ..blank(true) })
    }

    fn files_read(&mut self, args: &[(String, String)]) -> Done {
        let (f, real) = match self.guard.open(&self.resolve(arg(args, "file").unwrap_or(""))) {
            Ok(x) => x,
            Err(r) => return refused(r, "file"),
        };
        if !f.metadata().is_ok_and(|m| m.is_file()) {
            return not_found("file", "files");
        }
        let mut raw = Vec::new();
        let doc = Doc::of(&real).filter(|d| !d.is_plain());
        if doc.is_some() && f.metadata().is_ok_and(|m| m.len() > MAX_DOC) {
            return plain(err("invalid_arg", Some("The file is too large to read. Tell the user.")));
        }
        if f.take(if doc.is_some() { MAX_DOC } else { MAX_FILE }).read_to_end(&mut raw).is_err() {
            return plain(err("failed", Some("The action failed. Check with files.get, then retry once or tell the user.")));
        }
        let mut hint = None;
        let text = match (doc, &self.office) {
            (Some(_), None) => return plain(err("invalid_arg", Some(HINT_NO_OFFICE))),
            (Some(d), Some(o)) => match o.read(d, &raw) {
                Ok(m) => {
                    if !m.lost.is_empty() {
                        hint = Some(format!("The file also has things that this text does not show: {}. Tell the user if it matters.", m.lost.join("; ")));
                    }
                    fold(&String::from_utf8_lossy(&m.data))
                }
                Err(e) => return plain(err("invalid_arg", Some(&format!("The file could not be read, because {e}. Tell the user.")))),
            },
            _ if raw.contains(&0) || raw.starts_with(b"%PDF") => return plain(err("invalid_arg", Some(HINT_BINARY))),
            _ => String::from_utf8_lossy(&raw).into_owned(),
        };
        if holds_private_key(&text) {
            return refused(Refused::Secret, "file");
        }
        let pick = arg(args, "match").map(str::to_lowercase);
        let lines: Vec<&str> = text.lines().filter(|l| pick.as_ref().is_none_or(|m| l.to_lowercase().contains(m))).collect();
        if lines.is_empty() && pick.is_some() {
            return not_found("match", "files");
        }
        let num = |k: &str, d: usize| arg(args, k).and_then(|s| s.parse::<usize>().ok()).unwrap_or(d).max(1);
        let start = num("start", 1) - 1;
        let shown: Vec<String> = lines.iter().skip(start).take(num("limit", MAX_LINES).min(MAX_LINES)).map(|l| l.chars().take(MAX_CHARS).collect()).collect();
        let more = lines.len().saturating_sub(start + shown.len());
        Done { shown: Outcome { text: Some(shown.join("\n")), more: (more > 0).then_some(more as u32), hint, ..blank(true) }, full: text, policy: "allow" }
    }

    /// The newest files in the allowed folders, for the state summary: handle, path, time.
    pub fn recent(&mut self, n: usize) -> Vec<(String, String, String)> {
        let mut es: Vec<Entry> = Vec::new();
        for b in self.guard.roots.clone() {
            es.extend(self.walk(&b, true, |e| !e.dir).0);
        }
        es.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
        es.dedup_by(|a, b| a.path == b.path);
        es.truncate(n);
        es.iter().map(|e| (self.handle_for('f', &e.path.to_string_lossy()), self.shown(&e.path, false), self.clock.minute(e.modified))).collect()
    }

    // ---------- system and processes ----------

    fn system_get(&mut self, what: &str) -> Done {
        let read = |p: &str| fs::read_to_string(p).unwrap_or_default();
        let field = |text: &str, key: &str, sep: char| {
            text.lines().find_map(|l| l.split_once(sep).filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().trim_matches('"').to_string())).unwrap_or_default()
        };
        let rows: Vec<Vec<(&str, String)>> = match what {
            "os" => {
                let r = read("/etc/os-release");
                vec![vec![("name", field(&r, "NAME", '=')), ("version", field(&r, "VERSION_ID", '=')), ("kernel", read("/proc/sys/kernel/osrelease").trim().into())]]
            }
            "cpu" => {
                let c = read("/proc/cpuinfo");
                let n = c.lines().filter(|l| l.starts_with("processor")).count();
                vec![vec![("model", field(&c, "model name", ':')), ("cores", n.to_string()), ("load", read("/proc/loadavg").split(' ').next().unwrap_or("").into())]]
            }
            "memory" => {
                let m = read("/proc/meminfo");
                let b = |k| field(&m, k, ':').split(' ').next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
                let (total, free) = (b("MemTotal"), b("MemAvailable"));
                vec![vec![("total", fmt_size(total)), ("used", fmt_size(total.saturating_sub(free))), ("free", fmt_size(free))]]
            }
            "disk" => self.disks(),
            "network" => {
                let up = fs::read_dir("/sys/class/net").into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| {
                    n != "lo" && Path::new(&format!("/sys/class/net/{n}/device")).exists() && read(&format!("/sys/class/net/{n}/operstate")).trim() == "up"
                });
                vec![match up {
                    Some(n) => vec![("state", "connected".into()), ("name", n)],
                    None => vec![("state", "disconnected".into())],
                }]
            }
            "uptime" => {
                let u = read("/proc/uptime").split('.').next().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                vec![vec![("since", self.clock.minute(clock::now() - u)), ("up", format!("{}h {}m", u / 3600, u % 3600 / 60))]]
            }
            "time" => vec![vec![("now", self.clock.minute(clock::now())), ("zone", clock::zone())]],
            "battery" => {
                let b = fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.join("capacity").exists() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT")));
                let Some(b) = b else { return plain(err("unavailable", Some("This computer has no battery."))) };
                let g = |f: &str| read(&b.join(f).to_string_lossy()).trim().to_string();
                vec![vec![("level", g("capacity") + "%"), ("state", g("status").to_lowercase())]]
            }
            _ => return plain(err("unavailable", Some(&format!("{what} is not available now. Tell the user.")))),
        };
        let rows = rows.into_iter().map(|r| Ordered(r.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), Scalar::Text(v))).collect())).collect();
        plain(Outcome { data: Some(Data::Rows(rows)), ..blank(true) })
    }

    /// The disk that holds the home folder, and mounted user disks.
    fn disks(&self) -> Vec<Vec<(&'static str, String)>> {
        let mut rows = Vec::new();
        let mut places = vec![self.guard.home.clone()];
        let user = self.guard.home.file_name().map(PathBuf::from).unwrap_or_default();
        places.extend(fs::read_dir(Path::new("/run/media").join(user)).into_iter().flatten().flatten().map(|e| e.path()));
        for p in places {
            let Ok(o) = Command::new("/usr/bin/df").args(["-B1", "--output=target,size,used,avail"]).arg(&p).output() else { continue };
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            let c: Vec<&str> = text.lines().nth(1).unwrap_or("").split_whitespace().collect();
            if let [mount @ .., size, used, free] = c.as_slice() {
                let b = |s: &str| fmt_size(s.parse().unwrap_or(0));
                rows.push(vec![("mount", mount.join(" ")), ("size", b(size)), ("used", b(used)), ("free", b(free))]);
            }
        }
        rows
    }

    fn processes_find(&mut self, args: &[(String, String)]) -> Done {
        let Ok(o) = Command::new("/usr/bin/ps").args(["-eo", "pid=,user:32=,pcpu=,rss=,args="]).output() else {
            return plain(err("failed", Some("The action failed. Check with processes.find, then retry once or tell the user.")));
        };
        struct P {
            pid: String,
            user: String,
            cpu: f64,
            rss: u64,
            name: String,
        }
        let query = arg(args, "query").map(str::to_lowercase);
        let mut ps: Vec<P> = String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let (pid, user, cpu, rss) = (w.next()?.to_string(), w.next()?.to_string(), w.next()?.parse().ok()?, w.next()?.parse().ok()?);
                Some(P { pid, user, cpu, rss, name: process_name(&w.collect::<Vec<_>>()) })
            })
            .filter(|p| !p.name.starts_with("ps ") && p.name != "ps" && query.as_ref().is_none_or(|q| p.name.to_lowercase().contains(q)))
            .collect();
        if arg(args, "sort") == Some("memory") { ps.sort_by(|a, b| b.rss.cmp(&a.rss)) } else { ps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu)) }
        if ps.is_empty() {
            return not_found("query", "processes");
        }
        let total = ps.len();
        let full = record(&ps, |p| format!("{}\t{}\t{}\t{}\t{}", p.pid, p.user, p.cpu, p.rss, p.name), false);
        ps.truncate(arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS));
        let more = total - ps.len();
        let rows = ps
            .iter()
            .map(|p| {
                Ordered(vec![
                    ("h".into(), Scalar::Text(self.handle_for('r', &format!("pid:{}:{}", p.pid, p.name)))),
                    ("name".into(), Scalar::Text(p.name.clone())),
                    ("user".into(), Scalar::Text(p.user.clone())),
                    ("cpu".into(), Scalar::Text(format!("{}%", p.cpu.round()))),
                    ("memory".into(), Scalar::Text(fmt_size(p.rss * 1024))),
                ])
            })
            .collect();
        Done { shown: Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) }, full, policy: "allow" }
    }
}

/// Paragraphs of a document are one long line each; a line of a result is cut after `MAX_CHARS`.
fn fold(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + t.len() / 100);
    for l in t.lines() {
        let mut n = 0;
        for w in l.split_inclusive(' ') {
            let len = w.chars().count();
            if n > 0 && n + len > MAX_CHARS {
                out.push('\n');
                n = 0;
            }
            // One very long word, as an address.
            for c in w.chars() {
                if n == MAX_CHARS {
                    out.push('\n');
                    n = 0;
                }
                out.push(c);
                n += 1;
            }
        }
        out.push('\n');
    }
    out
}

/// The program, plus the script for an interpreter. Other arguments stay out: they can hold secrets.
fn process_name(args: &[&str]) -> String {
    let base = |s: &str| s.rsplit('/').next().unwrap_or(s).to_string();
    let Some(first) = args.first() else { return String::new() };
    if first.starts_with('[') {
        return args.join(" "); // kernel thread
    }
    let name = base(first);
    let runs_scripts = ["python", "node", "bash", "sh", "perl", "ruby", "gjs"].iter().any(|i| name == *i || (name.starts_with(i) && name[i.len()..].chars().all(|c| c.is_ascii_digit() || c == '.')));
    match args.get(1) {
        Some(s) if runs_scripts && !s.starts_with('-') && !s.contains('=') => format!("{name} {}", base(s)),
        _ => name,
    }
}

/// A list as JSON lines of text for the record, with its true length.
pub fn record<T>(items: &[T], line: impl Fn(&T) -> String, cut: bool) -> String {
    let rows: Vec<String> = items.iter().take(MAX_RECORDED_ROWS).map(|i| json_str(&line(i))).collect();
    format!("{{\"total\":{},\"search_cut\":{cut},\"rows\":[{}]}}", items.len(), rows.join(","))
}
