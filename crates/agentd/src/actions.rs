//! The reading actions on the real computer, with the result shapes of 02 and 06. The changing
//! ones are in `changes.rs`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, UNIX_EPOCH};

use agentos_core::format::{fmt_size, is_type};
use agentos_core::render::json_str;
use agentos_core::types::{Data, Ordered, Outcome, Scalar};

use crate::browser::{self, Act, Address, Aim, Fail, Outline, Spot, address};
use crate::changes::Web;
use crate::claude_logs::Logs;
use crate::clock::{self, Clock};
use crate::convert::{Converters, Doc, MAX_DOC};
use crate::guard::{Guard, Refused, Wish, holds_private_key};
use crate::search;
use crate::sites;
use crate::tool::{Broken, Helper};
use crate::vault::Vault;

/// The actions that work now, by name. The list never changes during a run, so the server can reuse
/// the part of the prompt that holds it.
const READS: [&str; 18] = [
    "ask", "calendar.find", "claude.find", "claude.get", "email.find", "email.get", "files.find", "files.get", "files.read", "processes.find", "reply", "sheets.get", "suggest", "system.get", "tabs.find", "tabs.get", "tools.find", "vault.get",
];
const ALL: [&str; 45] = [
    "ask", "calendar.create", "calendar.delete", "calendar.find", "claude.find", "claude.get", "docs.create", "docs.edit", "docs.export", "docs.set", "docs.write", "email.create", "email.find", "email.get", "email.send", "files.compress", "files.copy", "files.create", "files.delete", "files.edit",
    "files.extract", "files.find", "files.get", "files.move", "files.read", "files.write", "page.click", "page.fill", "page.type", "processes.find", "reply", "sheets.get", "sheets.set", "suggest", "system.get", "tabs.close", "tabs.find", "tabs.focus", "tabs.get", "tools.find", "undo.apply",
    "undo.find", "vault.get", "web.find", "web.open",
];

/// They open office files, so they need the converters.
const OFFICE: [&str; 6] = ["docs.edit", "docs.export", "docs.set", "docs.write", "sheets.get", "sheets.set"];

/// What this computer has and the settings allow.
#[derive(Debug, Clone, Copy, Default)]
pub struct Has {
    pub office: bool,
    pub browser: bool,
    pub mail: bool,
    pub calendar: bool,
    pub logs: bool,
}

pub fn offered(has: Has) -> Vec<&'static str> {
    let on = |a: &str| match a.split('.').next().unwrap_or("") {
        "page" | "tabs" | "vault" | "web" => has.browser,
        "email" => has.mail,
        "calendar" => has.calendar,
        "claude" => has.logs,
        _ => has.office || !OFFICE.contains(&a),
    };
    ALL.into_iter().filter(|a| on(a)).collect()
}

/// Needs the user's yes; `web.find` too, because its words leave this computer. `web.open` has a rule of its own on top (`Address::asked_for`).
pub fn is_change(action: &str) -> bool {
    ALL.contains(&action) && !READS.contains(&action) && !["undo.find", "tabs.focus"].contains(&action)
}

/// Arguments that name a file or folder (01).
const PATHS: [&str; 5] = ["file", "folder", "path", "source", "dest"];

pub const MAX_ROWS: usize = 10;
/// A form has many fields, and `page.fill` takes them together.
const MAX_ELEMENTS: usize = 30;
/// So long the next page of a form gets to come after a press.
const LEADS_ON: Duration = Duration::from_secs(3);
const MAX_LINES: usize = 50;
/// Claude reads far more of a web page at once than the local model, which has little room (D99): lines or
/// elements, and characters, so that the question "Send this to Anthropic?" can still show all of it.
const CLAUDE_LINES: usize = 300;
const CLAUDE_CHARS: usize = 17_000;
pub const MAX_CHARS: usize = 160;
const MAX_FILE: u64 = 2_000_000;
const MAX_VISITED: usize = 300_000;
const MAX_WALK: Duration = Duration::from_secs(5);
const MAX_RECORDED_ROWS: usize = 500;

const HINT_OUTSIDE: &str = "This is not in a folder you may read. If you guessed the path, call files.find with only its name as query. Else tell the user.";
const HINT_SECRET: &str = "This may hold a secret, so the assistant may not read it. Tell the user.";
const HINT_BINARY: &str = "This is not a text file, a PDF, or a Word, Excel or LibreOffice document. Tell the user.";
const HINT_NO_OFFICE: &str = "PDF and office files cannot be read, because the converters are not installed. Tell the user.";
const HINT_NO_TAB: &str = "There is no such tab. Call tabs.find and use its handle.";
const NO_LINE: &str = "the list has no such line";
const HINT_NO_ELEMENT: &str = "There is no such element now, or the page changed. Call tabs.get with what=elements and use a handle from it.";
const HINT_NO_PAGE: &str = "No page is open in the AgentOS browser window. The user's own Firefox cannot be seen. Open a page with web.open, or tell the user.";
const HINT_OWN: &str = "The site may refuse a browser that a program runs. Do not try again: call web.open with the same url and where=own_browser, and the user can go on there.";
const HINT_PRIVATE: &str = "This is an address of this computer or the home network, which the assistant may not open. Tell the user.";
const HINT_TOOLS: &str = "There are no other tools yet. Use a listed tool, or tell the user it is not possible yet.";

/// One line with more fields in it, as the local model writes them now and then: `e1 = Anna | e2 = Berg`.
/// Else all of it would go into the first field (D102).
fn parted(line: &str) -> Vec<&str> {
    let begins = |t: &str| {
        let t = t.trim_start().strip_prefix('e').unwrap_or("");
        let rest = t.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < t.len() && rest.trim_start().starts_with('=')
    };
    if !begins(line) {
        return vec![line];
    }
    let (mut l, mut from) = (Vec::new(), 0);
    for (i, _) in line.match_indices(['|', ';', ',']).filter(|(i, _)| begins(&line[i + 1..])) {
        l.push(&line[from..i]);
        from = i + 1;
    }
    l.push(&line[from..]);
    l
}

/// The lines `e5 = value` of `page.fill`. A line that does not start like that belongs to the value before it.
pub fn fields(args: &[(String, String)]) -> Vec<(String, String)> {
    let mut l: Vec<(String, String)> = Vec::new();
    for line in arg(args, "fields").unwrap_or("").lines().flat_map(parted) {
        let start = line.split_once('=').map(|(h, v)| (h.trim(), v.trim())).filter(|(h, _)| h.strip_prefix('e').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
        match (start, l.last_mut()) {
            (Some((h, v)), _) => l.push((h.into(), v.into())),
            (None, Some(last)) => last.1 += &format!("\n{line}"),
            (None, None) if line.trim().is_empty() => {}
            // Its handle is empty, so it is refused.
            (None, None) => l.push((String::new(), line.into())),
        }
    }
    l
}

/// The element that a call is about; of `page.fill` the first.
fn element(args: &[(String, String)]) -> Option<String> {
    arg(args, "element").map(|e| e.trim().to_string()).or_else(|| fields(args).into_iter().next().map(|f| f.0))
}

/// What the model sees, and the full result for the record.
pub struct Done {
    pub shown: Outcome,
    pub full: String,
    /// `allow` or why the policy refused.
    pub policy: &'static str,
    /// The place was refused, but the user can be asked to allow this folder (D90).
    pub wish: Option<Wish>,
    /// What Claude gets in place of `shown` (D91). Without it a private result does not go there.
    pub to_claude: Option<Outcome>,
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
    pub browser: Option<browser::Shared>,
    /// The second browser, without any login (D93).
    pub empty: Option<browser::Shared>,
    /// This call opens and searches in the second one.
    pub in_empty: bool,
    /// Claude made this call.
    pub for_claude: bool,
    /// What the user was asked in this request, the request itself, and the keys that were read (D106).
    pub asked: Vec<String>,
    pub searx: Option<search::Shared>,
    pub mail: Option<Helper>,
    pub calendar: Option<Helper>,
    /// What Claude did before. Only the local model gets it.
    pub logs: Option<Logs>,
    /// What was learned about the pages of a site (D102), and what this request has tried there.
    pub sites: Option<Arc<sites::Store>>,
    pub trail: sites::Shared,
    /// The saved values of the user (D104).
    pub vault: Option<Arc<Vault>>,
    /// Stops a slow page.
    pub cancel: Arc<AtomicBool>,
    /// Shared with the changes that run beside the model.
    handles: Arc<Mutex<Handles>>,
}

#[derive(Default)]
struct Handles {
    all: Vec<(String, String)>,
    next: HashMap<char, u32>,
    /// What a mail or an event is called, for the window.
    names: HashMap<String, String>,
    /// Events whose overlap the model has heard of.
    warned: HashSet<String>,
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
    Done { shown: o, full: String::new(), policy: "allow", wish: None, to_claude: None }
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
        Ok(Actions { guard, skip: skip.to_vec(), clock: Clock::new()?, trash: crate::changes::trash_folder(), office: None, browser: None, empty: None, in_empty: false, for_claude: false, asked: Vec::new(), searx: None, mail: None, calendar: None, logs: None, sites: None, vault: None, trail: Default::default(), cancel: Arc::default(), handles: Arc::default() })
    }

    /// For another thread: the same settings and the same handles.
    pub fn twin(&self) -> Result<Actions, String> {
        Ok(Actions { guard: self.guard.clone(), skip: self.skip.clone(), clock: Clock::new()?, trash: self.trash.clone(), office: self.office.as_ref().map(Converters::twin), browser: self.browser.clone(), empty: self.empty.clone(), in_empty: false, for_claude: self.for_claude, asked: self.asked.clone(), searx: self.searx.clone(), mail: self.mail.clone(), calendar: self.calendar.clone(), logs: self.logs.clone(), sites: self.sites.clone(), vault: self.vault.clone(), trail: self.trail.clone(), cancel: self.cancel.clone(), handles: self.handles.clone() })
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
            "tabs.find" => self.tabs_find(args),
            "tabs.get" => self.tabs_get(args),
            "vault.get" => self.vault_get(arg(args, "key").unwrap_or("")),
            "tabs.focus" => self.tabs_focus(args),
            "email.find" => self.email_find(args),
            "email.get" => self.email_get(args),
            "calendar.find" => self.calendar_find(args),
            "claude.find" => self.claude_find(args),
            "claude.get" => self.claude_get(args),
            "web.open" => match web_address(args) {
                Ok(a) => self.open_page(&a.text),
                Err(d) => d,
            },
            "tools.find" => plain(err("not_found", Some(HINT_TOOLS))),
            _ => plain(err("unknown_tool", Some(HINT_TOOLS))),
        }
    }

    pub fn handle_for(&self, prefix: char, key: &str) -> String {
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

    /// What stands behind a handle.
    pub fn key_of(&self, prefix: char, v: &str) -> Option<String> {
        self.handles().all.iter().find(|(h, _)| h == v.trim() && h.starts_with(prefix)).map(|(_, k)| k.clone())
    }

    pub fn call_it(&self, handle: &str, name: &str) {
        self.handles().names.insert(handle.into(), name.into());
    }

    /// True the first time.
    pub fn warned(&self, key: &str) -> bool {
        self.handles().warned.insert(key.into())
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

    /// The folder that a reading call needs and that is not allowed yet.
    pub fn wanted(&self, args: &[(String, String)]) -> Option<Wish> {
        let p = self.resolve(arg(args, "file").or(arg(args, "folder"))?);
        matches!(self.guard.check(&p), Err(Refused::Outside)).then(|| self.guard.wish(&p, false))?
    }

    /// The user's request names a place that is there, but not allowed yet. The model looks for names in
    /// the allowed folders first, and would say that there is no such file (D90). True = `query` looks for
    /// exactly this file, so one of the same name elsewhere is not the one that is meant.
    pub fn named(&self, request: &str, query: &str) -> Option<(bool, String)> {
        let quote = |c: char| "\"'`“”‘’".contains(c);
        let words: Vec<&str> = request.split(|c: char| c.is_whitespace() || quote(c)).map(|w| w.trim_end_matches(|c| ".,;:!?)".contains(c))).filter(|w| !w.is_empty()).collect();
        let new = |p: PathBuf| (matches!(self.guard.check(&p), Err(Refused::Outside)) && self.guard.wish(&p, false).is_some()).then_some(p);
        let paths = request.split(quote).map(str::trim).chain(words.iter().copied()).filter(|w| w.starts_with("~/") || w.starts_with('/'));
        if let Some(p) = paths.map(|w| self.guard.expand(w)).find_map(new) {
            let at = self.shown(&p, p.is_dir());
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let mut words = query.split(|c: char| c.is_whitespace() || "*/".contains(c)).filter(|w| !w.is_empty()).peekable();
            let same = p.is_file() && words.peek().is_some() && words.all(|w| name.contains(&w.to_lowercase()));
            return Some((same, format!("The request names {at}, which is there, but not in the folders searched here. Use this path in your next call; the user is then asked to allow it.")));
        }
        // "my Music folder": a folder of the home folder by its name, not just any word.
        let folder = |(i, w): (usize, &&str)| {
            let next = words.get(i + 1).is_some_and(|n| ["folder", "directory"].contains(n));
            let same = |n: &str| n == *w || (next && n.eq_ignore_ascii_case(w));
            fs::read_dir(&self.guard.home).ok()?.flatten().find(|e| e.file_name().to_str().is_some_and(same)).and_then(|e| new(e.path()).filter(|p| p.is_dir()))
        };
        let at = self.shown(&words.iter().enumerate().find_map(folder)?, true);
        Some((false, format!("The request may mean the folder {at}, which was not searched here. Call files.find with folder={at}; the user is then asked to allow it.")))
    }

    /// `run`, and for a search that found nothing what the request says about the place (D90).
    pub fn look(&mut self, request: &str, action: &str, args: &[(String, String)], may_ask: bool) -> Done {
        let mut d = self.run(action, args);
        if action == "files.find" && may_ask {
            match self.named(request, arg(args, "query").unwrap_or("")) {
                Some((true, hint)) => d.shown = err("not_found", Some(&hint)),
                Some((_, hint)) => d.shown.hint = Some(hint),
                None => {}
            }
        }
        d
    }

    /// The arguments as a person reads them: the path in place of a handle.
    pub fn with_paths(&self, args: &[(String, String)]) -> Vec<(String, String)> {
        args.iter()
            .map(|(k, v)| if k == "tab" { (k.clone(), self.page_name(v)) } else if ["message", "reply_to", "event"].contains(&k.as_str()) { (k.clone(), self.handles().names.get(v).unwrap_or(v).clone()) } else { match self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('f')) {
                Some((_, p)) if PATHS.contains(&k.as_str()) => (k.clone(), self.shown(Path::new(p), Path::new(p).is_dir())),
                _ => (k.clone(), v.clone()),
            } })
            .collect()
    }

    /// The address of a tab in place of its handle.
    fn page_name(&self, v: &str) -> String {
        let key = self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('b')).map(|(_, k)| k.clone());
        key.and_then(|k| [&self.empty, &self.browser].into_iter().flatten().find_map(|b| b.try_lock().ok()?.name_of(&k).cloned())).unwrap_or_else(|| v.to_string())
    }

    /// `~/…` in the home folder, a trailing `/` for a folder.
    pub fn shown(&self, p: &Path, dir: bool) -> String {
        self.guard.shown(p, dir)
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
            _ => (self.guard.roots(), true),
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
        Done { shown: Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None }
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
        let Some((shown, more)) = part(&text, args) else { return not_found("match", "files") };
        Done { shown: Outcome { text: Some(shown), more, hint, ..blank(true) }, full: text, policy: "allow", wish: None, to_claude: None }
    }

    // ---------- the browser ----------

    /// The browser that new pages open in.
    fn here(&self) -> &Option<browser::Shared> {
        if self.in_empty && self.empty.is_some() { &self.empty } else { &self.browser }
    }

    /// The browser that has this tab.
    fn with_tab(&self, target: &str) -> &Option<browser::Shared> {
        let there = self.empty.as_ref().is_some_and(|b| b.lock().unwrap_or_else(|p| p.into_inner()).has(target));
        if there { &self.empty } else { &self.browser }
    }

    /// Is what this call shows open to everybody? Only a page that a search found, in the second
    /// browser, as long as nobody typed anything there.
    pub fn is_public(&self, action: &str, args: &[(String, String)]) -> bool {
        let Some(b) = &self.empty else { return false };
        let b = b.lock().unwrap_or_else(|p| p.into_inner());
        let target = match action {
            "web.open" => return self.in_empty && b.untouched(),
            "tabs.get" => self.key_of('b', arg(args, "tab").unwrap_or("").trim()),
            "page.click" | "page.type" | "page.fill" => element(args).and_then(|e| self.key_of('e', &e)).and_then(|k| Spot::from_key(&k)).map(|s| s.target),
            _ => None,
        };
        b.untouched() && target.is_some_and(|t| b.has(&t))
    }

    /// The handle of the tab that this call is about.
    pub fn tab_in(&self, args: &[(String, String)]) -> Option<String> {
        match element(args) {
            Some(e) => self.key_of('e', &e).and_then(|k| Spot::from_key(&k)).map(|s| self.handle_for('b', &s.target)),
            None => arg(args, "tab").map(|t| t.trim().to_string()),
        }
    }

    /// Is this tab of the AgentOS browser still open?
    pub fn has_tab(&self, target: &str) -> bool {
        let there = |b: &browser::Shared| b.lock().unwrap_or_else(|p| p.into_inner()).running();
        self.browser.as_ref().is_some_and(there) && self.browse(&self.browser, |b, c| b.tabs(c)).is_ok_and(|l| l.iter().any(|t| t.target == target))
    }

    /// Ends the second browser and forgets all that it had.
    pub fn close_empty(&self) {
        if let Some(mut b) = self.empty.as_ref().and_then(|b| b.try_lock().ok()).filter(|b| b.running()) {
            b.stop();
        }
    }

    /// Runs `f` in a browser. Whatever the tool says is only for the record.
    fn browse<T>(&self, which: &Option<browser::Shared>, f: impl FnOnce(&mut browser::Browser, &AtomicBool) -> Result<T, Fail>) -> Result<T, Done> {
        let Some(b) = which else { return Err(plain(err("unavailable", Some("The browser is not set up. Tell the user.")))) };
        let mut b = b.lock().unwrap_or_else(|p| p.into_inner());
        let r = f(&mut b, &self.cancel);
        if let Some(h) = b.head() {
            self.trail.lock().unwrap_or_else(|p| p.into_inner()).here = Some(self.hidden(&h));
        }
        drop(b);
        r.map_err(|e| match e {
            Fail::NoTab => plain(err("not_found", Some(HINT_NO_TAB))),
            Fail::Private => Done { policy: "blocked: this PC or the home network", ..plain(err("blocked", Some(HINT_PRIVATE))) },
            Fail::Changed => plain(err("not_found", Some(HINT_NO_ELEMENT))),
            Fail::Disabled => plain(err("failed", Some("This is disabled now, so nothing was done. Look with tabs.get, what=elements: flags says which required fields are empty."))),
            Fail::NoPassword => plain(err("failed", Some("There is no saved password in the keyring, or it is locked. The user has to type it in the browser window. Tell the user."))),
            Fail::NoSecret => plain(err("failed", Some("This secret value is not in the keyring any more, or it is locked. Tell the user."))),
            Fail::NoOption(l) if l.is_empty() => plain(err("failed", Some("The list of the page has no line with exactly this text, or more than one. Look with tabs.get, what=elements, and click the right line."))),
            Fail::NoOption(l) => plain(Outcome { data: Some(Data::Rows(vec![Ordered(vec![("problem".into(), Scalar::Text(NO_LINE.into())), ("lines".into(), Scalar::Text(joined(&l)))])])), ..err("failed", Some("Take one of the lines in data, word for word.")) }),
            Fail::Person(url) => plain(err("unavailable", Some(&format!("The search site wants proof that a person is searching, so there are no results. This does not mean that nothing exists. Do not search again. Tell the user; web.open with url={url} and where=own_browser opens the search in the user's own browser.")))),
            Fail::Late => plain(err("unavailable", Some("The page did not load in time. It may be there by now: look with tabs.find, or tell the user."))),
            Fail::Cancelled => plain(err("unavailable", Some("The user stopped it."))),
            Fail::Tool(e) if e.contains("NAME_NOT_RESOLVED") || e.contains("UNKNOWN_HOST") => Done { full: e, ..plain(err("unavailable", Some("There is no such site, or this computer is offline. Tell the user."))) },
            Fail::Tool(e) => Done { full: e, ..plain(err("unavailable", Some("The browser could not do it. Tell the user."))) },
        })
    }

    fn tab_of(&self, args: &[(String, String)]) -> Result<String, Done> {
        let v = arg(args, "tab").unwrap_or("").trim();
        self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('b')).map(|(_, k)| k.clone()).ok_or_else(|| plain(err("not_found", Some(HINT_NO_TAB))))
    }

    fn tab_rows(&mut self, tabs: &[browser::Tab]) -> Data {
        let row = |t: &browser::Tab| {
            let mut r = vec![("h".into(), Scalar::Text(self.handle_for('b', &t.target))), ("title".into(), Scalar::Text(cut(&t.title))), ("url".into(), Scalar::Text(cut(&t.url)))];
            r.extend(t.current.then(|| ("flags".into(), Scalar::Text("active".into()))));
            Ordered(r)
        };
        Data::Rows(tabs.iter().map(row).collect())
    }

    fn tabs_find(&mut self, args: &[(String, String)]) -> Done {
        let mut tabs = match self.browse(&self.browser, |b, c| b.tabs(c)) {
            Ok(t) => t,
            Err(d) => return d,
        };
        let query = arg(args, "query").unwrap_or("").to_lowercase();
        let any = !tabs.is_empty();
        tabs.retain(|t| query.split([' ', '*']).all(|w| t.title.to_lowercase().contains(w) || t.url.to_lowercase().contains(w)));
        if tabs.is_empty() {
            return plain(err("not_found", Some(if any { "No open page has these words. Call tabs.find without query to see all, or open the page with web.open." } else { HINT_NO_PAGE })));
        }
        let more = tabs.len().saturating_sub(MAX_ROWS);
        let full = record(&tabs, |t| format!("{}\t{}", t.title, t.url), false);
        tabs.truncate(MAX_ROWS);
        Done { shown: Outcome { data: Some(self.tab_rows(&tabs)), more: (more > 0).then_some(more as u32), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None }
    }

    /// One normal value of the user. A secret one is never read out.
    fn vault_get(&self, key: &str) -> Done {
        let key = key.trim().trim_start_matches(crate::vault::WORD);
        match self.vault.as_ref().map(|v| (v.get(key), v.put(&format!("{}{key}", crate::vault::WORD)))) {
            Some((Some(e), _)) if e.secret => Done { policy: "blocked: secret value", ..plain(err("blocked", Some("This value is secret. You never see it. Write vault:<key> as the value of its field.")))  },
            Some((Some(e), _)) => plain(Outcome { data: Some(Data::Rows(vec![Ordered(vec![("key".into(), Scalar::Text(e.key)), ("value".into(), Scalar::Text(e.value))])])), ..blank(true) }),
            Some((None, Err(why))) => plain(err("not_found", Some(&why))),
            _ => plain(err("unavailable", Some("No values are saved. Ask the user."))),
        }
    }

    fn tabs_get(&mut self, args: &[(String, String)]) -> Done {
        // Else it would begin at the top each time, and a long form would never be read to its end.
        if arg(args, "start").is_some_and(|s| !s.trim().parse::<usize>().is_ok_and(|n| n > 0)) {
            return plain(err("invalid_arg", Some("start is a line number, such as 31 after the first 30 lines. To look for words use match.")));
        }
        let target = match self.tab_of(args) {
            Ok(t) => t,
            Err(d) => return d,
        };
        if arg(args, "what") != Some("elements") {
            let (tab, text) = match self.browse(self.with_tab(&target), |b, c| b.text(&target, c)) {
                Ok((tab, t)) => (tab, fold(&t)),
                Err(d) => return d,
            };
            // A tab may have moved on since the model saw it: say which page this is.
            let page = (first(args) == 1).then(|| self.tab_rows(std::slice::from_ref(&tab)));
            if text.is_empty() {
                return plain(err("unavailable", Some(&format!("The page shows no text, also after a wait. It may have only pictures. {HINT_OWN}"))));
            }
            let (lines, chars) = if self.for_claude { (CLAUDE_LINES, CLAUDE_CHARS) } else { (MAX_LINES, usize::MAX) };
            if let Some((shown, more)) = part_of(&text, args, lines, chars) {
                return Done { shown: Outcome { data: page, text: Some(shown), more, ..blank(true) }, full: text, policy: "allow", wish: None, to_claude: None };
            }
            // "Section 90" where the page says "Part 90": the model took the empty answer for proof.
            return match near(&text, arg(args, "match").unwrap_or("")) {
                Some((shown, more)) => Done {
                    shown: Outcome { data: page, text: Some(shown), more, hint: Some("No line has exactly these words. These lines have some of them.".into()), ..blank(true) },
                    full: text,
                    policy: "allow",
                    wish: None,
                    to_claude: None,
                },
                None => plain(err("not_found", Some("No line of the page has any of these words. Try another word, or read it without match."))),
            };
        }
        let find = arg(args, "match").unwrap_or("").to_lowercase();
        let skip = first(args) - 1;
        let most = if self.for_claude { CLAUDE_LINES } else { MAX_ELEMENTS };
        let (tab, total, mut es) = match self.browse(self.with_tab(&target), |b, c| b.elements(&target, &find, skip, most, c)) {
            Ok(x) => x,
            Err(d) => return d,
        };
        if es.is_empty() {
            let data = Some(self.tab_rows(std::slice::from_ref(&tab)));
            return plain(Outcome { data, ..err("not_found", Some("The page in this tab (see data) has no such link, button or field. Is it the right page? If not, open that with web.open. Else try without match.")) });
        }
        if self.for_claude {
            // 60 = the handle, the role and the tab beside the label.
            es.truncate(fitting(es.iter().map(|e| cut(&e.label).chars().count() + cut(&e.state.flags(e.role, &e.label)).chars().count() + 60), CLAUDE_CHARS));
        }
        let handle = arg(args, "tab").unwrap_or("").trim().to_string();
        let more = total.saturating_sub(skip + es.len());
        let rows = es
            .iter()
            .map(|e| {
                // Good for this page only: another address or label is another key.
                let s = Spot { target: tab.target.clone(), place: e.place.clone(), url: tab.url.clone(), role: e.role.into(), label: e.label.clone() };
                let h = self.handle_for('e', &s.key());
                let mut r = vec![("h".into(), Scalar::Text(h)), ("role".into(), Scalar::Text(e.role.into())), ("label".into(), Scalar::Text(cut(&e.label))), ("tab".into(), Scalar::Text(handle.clone()))];
                r.extend(Some(cut(&e.state.flags(e.role, &e.label))).filter(|f| !f.is_empty()).map(|f| ("flags".into(), Scalar::Text(f))));
                Ordered(r)
            })
            .collect();
        let hint = self.notes(&tab, &es);
        plain(Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), hint, ..blank(true) })
    }

    /// What was learned earlier about these elements (D102).
    fn notes(&self, tab: &browser::Tab, es: &[browser::Element]) -> Option<String> {
        let host = address(&tab.url).ok()?.host;
        let site = self.sites.as_ref()?.read(&host);
        let trail = || self.trail.lock().unwrap_or_else(|p| p.into_inner());
        if site.is_none() && trail().own.1.is_empty() {
            return None;
        }
        let now = self.outline(&tab.target)?;
        let there: Vec<_> = es
            .iter()
            .map(|e| {
                let s = Spot { target: tab.target.clone(), place: e.place.clone(), url: tab.url.clone(), role: e.role.into(), label: e.label.clone() };
                (self.handle_for('e', &s.key()), self.hidden(&e.label), e.role, e.state.format.is_some())
            })
            .collect();
        let mut t = trail();
        let l: Vec<String> = [t.own(&host, &now), site.and_then(|s| t.notes(&s, &now, &there))].into_iter().flatten().collect();
        (!l.is_empty()).then(|| l.join(" "))
    }

    fn hidden(&self, t: &str) -> String {
        self.vault.as_ref().map_or_else(|| t.to_string(), |v| v.hide(t))
    }

    /// The page as a whole; nothing when it cannot be read.
    fn outline(&self, target: &str) -> Option<Outline> {
        self.sites.as_ref()?;
        let mut o = self.browse(self.with_tab(target), |b, c| b.outline(target, c)).ok()?;
        // So no secret gets into a note, not even as a mark.
        if let Some(v) = &self.vault {
            o.headings.iter_mut().chain(o.items.iter_mut().map(|i| &mut i.label)).for_each(|t| *t = v.hide(t));
        }
        Some(o)
    }

    /// Notes are a help: a request goes on without them.
    fn note(&self, f: impl FnOnce(&sites::Store, &mut sites::Trail) -> Result<(), String>) {
        if let Some(s) = &self.sites
            && let Err(e) = f(s, &mut self.trail.lock().unwrap_or_else(|p| p.into_inner()))
        {
            eprintln!("{e}");
        }
    }

    /// When a page that is known opens, the result brings it along with its notes, so nobody has to read it first.
    fn with_known(&mut self, mut d: Done, tab: &browser::Tab, now: Option<Outline>) -> Done {
        let Some(now) = now.or_else(|| self.outline(&tab.target)).filter(|o| self.known(&tab.url, o)) else { return d };
        let h = self.handle_for('b', &tab.target);
        let said = d.shown.hint.clone().filter(|h| h.contains("another site")).unwrap_or_default();
        let page = self.tabs_get(&[("tab".into(), h.clone()), ("what".into(), "elements".into())]);
        if page.shown.ok {
            // What was said about the address stays; that the page has to be read does not.
            d.shown.hint = Some(format!("{said} This page is known: its links, buttons and fields are in data, so you need not read them again. {}", page.shown.hint.unwrap_or_default()).trim().to_string());
            (d.shown.data, d.shown.more) = (page.shown.data, page.shown.more);
        }
        // A page with nothing to fill is there to be read.
        if !now.items.iter().any(|i| ["field", "checkbox"].contains(&i.role)) {
            let page = self.tabs_get(&[("tab".into(), h)]);
            if page.shown.ok {
                d.full = format!("{}\n{}", d.full, page.full);
                (d.shown.text, d.shown.more) = (page.shown.text, page.shown.more);
                let own = address(&tab.url).ok().and_then(|a| self.trail.lock().unwrap_or_else(|p| p.into_inner()).own(&a.host, &now)).unwrap_or_default();
                d.shown.hint = Some(format!("{said} This page is known: its text came along, so you need not read it again. {own}").trim().to_string());
            }
        }
        d
    }

    /// Is there a note about this page?
    fn known(&self, url: &str, now: &Outline) -> bool {
        address(url).ok().and_then(|a| self.sites.as_ref()?.read(&a.host)).is_some_and(|s| sites::knows(&s, now))
    }

    fn tabs_focus(&mut self, args: &[(String, String)]) -> Done {
        match self.tab_of(args).and_then(|t| self.browse(self.with_tab(&t), |b, c| b.focus(&t, c))) {
            Ok(_) => plain(Outcome { changed: Some(format!("switched to {}", arg(args, "tab").unwrap_or("").trim())), ..blank(true) }),
            Err(d) => d,
        }
    }

    /// The element with this handle, as it is now.
    pub fn spot(&self, handle: &str) -> Result<(Spot, Aim), Done> {
        let v = handle.trim();
        let key = self.handles().all.iter().find(|(h, _)| h == v && h.starts_with('e')).map(|(_, k)| k.clone());
        let s = key.and_then(|k| Spot::from_key(&k)).ok_or_else(|| plain(err("not_found", Some(HINT_NO_ELEMENT))))?;
        let aim = self.browse(self.with_tab(&s.target), |b, c| b.look(&s, c))?;
        Ok((s, aim))
    }

    /// Something that is switched off cannot be clicked or filled. Said before anybody is asked, with
    /// the fields that may be the reason (D101).
    pub fn switched_off(&self, spot: &Spot) -> Done {
        let l = self.browse(self.with_tab(&spot.target), |b, c| b.open_points(&spot.target, c)).unwrap_or_default();
        let rows: Vec<_> = l.iter().filter_map(|e| Some(self.trouble(&Spot { target: spot.target.clone(), place: e.place.clone(), url: spot.url.clone(), role: e.role.into(), label: e.label.clone() }, e.state.problem()?, &e.state))).take(MAX_ELEMENTS).collect();
        let hint = if rows.is_empty() { "This is disabled now, so nothing was done. No field looks empty or wrong. Read the page with tabs.get: it may say what is missing." } else { "This is disabled now, so nothing was done. The fields in data keep the form from going on: fill them first, then read the page again." };
        plain(Outcome { data: (!rows.is_empty()).then_some(Data::Rows(rows)), ..err("failed", Some(hint)) })
    }

    /// A field that is not right. `problem` holds only words of ours.
    fn trouble(&self, s: &Spot, problem: &str, state: &browser::State) -> Ordered<Scalar> {
        let flags = cut(&state.flags(&s.role, &s.label));
        let mut r = vec![("h".into(), Scalar::Text(self.handle_for('e', &s.key()))), ("problem".into(), Scalar::Text(problem.into())), ("label".into(), Scalar::Text(cut(&s.label)))];
        r.extend((!flags.is_empty()).then(|| ("flags".into(), Scalar::Text(flags))));
        Ordered(r)
    }

    /// The tab of `tabs.close`, as it is now.
    pub fn tab_now(&self, args: &[(String, String)]) -> Result<browser::Tab, Done> {
        let t = self.tab_of(args)?;
        self.browse(self.with_tab(&t), |b, c| b.tab(&t, c))
    }

    /// Does what the user said yes to.
    pub fn web(&mut self, w: &Web, changed: &str) -> Done {
        let (spot, act) = match w {
            Web::Open { url } => return self.open_page(url),
            Web::Own { url } => {
                return match self.browse(&self.browser, |b, c| b.hand_over(url, c)) {
                    Ok(()) => plain(Outcome { changed: Some(changed.into()), hint: Some("You cannot see that browser. Tell the user to go on there.".into()), ..blank(true) }),
                    Err(d) => d,
                };
            }
            Web::Find { words, limit } => return self.search(words, *limit),
            Web::Close { target } => {
                return match self.browse(self.with_tab(target), |b, c| b.close_tab(target, c)) {
                    Ok(()) => plain(Outcome { changed: Some(changed.into()), ..blank(true) }),
                    Err(d) => d,
                };
            }
            Web::Fill { fields, .. } => return self.fill(fields, changed),
            Web::Act { spot, act, .. } => (spot, act),
        };
        let host = address(&spot.url).map(|a| a.host).unwrap_or_default();
        let presses = matches!(act, Act::Click) && ["button", "submit"].contains(&spot.role.as_str());
        let before = if presses { self.outline(&spot.target).filter(|o| o.items.iter().any(|i| i.role != "link" && i.role != "button") || self.known(&spot.url, o)) } else { None };
        {
            let mut t = self.trail.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(b) = &before {
                t.look(b);
            }
            // What stands in the fields after this step can come from the page.
            t.wrote.clear();
            if let Act::Type { text, .. } | Act::Pick { text, .. } = act {
                t.private(text);
            }
        }
        match self.browse(self.with_tab(&spot.target), |b, c| b.act(spot, act, c)) {
            Ok(None) => plain(Outcome { changed: Some(changed.into()), hint: Some("The page closed its tab. Tell the user.".into()), ..blank(true) }),
            Ok(Some((tab, new))) => {
                let hint = if new {
                    Some("It opened a new tab, which is in front now.")
                } else if tab.url != spot.url {
                    Some("Another page is there now. Read it with tabs.get before you say what happened.")
                } else {
                    matches!(act, Act::Click).then_some("The page may look different now. Read it with tabs.get before you say what happened.")
                };
                let full = format!("{}\n{}", tab.url, tab.title);
                let data = self.tab_rows(std::slice::from_ref(&tab));
                let d = Done { shown: Outcome { changed: Some(changed.into()), data: Some(data), hint: hint.map(str::to_string), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None };
                if new || !matches!(act, Act::Click) {
                    return d;
                }
                // A page that is drawn by itself may come a moment later.
                let mut after = self.outline(&tab.target);
                let t = std::time::Instant::now();
                let ready = before.as_ref().is_some_and(Outline::may_go);
                while ready && t.elapsed() < LEADS_ON && before.as_ref().zip(after.as_ref()).is_some_and(|(b, a)| sites::same_page(b, a)) {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    after = self.outline(&tab.target);
                }
                let Some(now) = after else { return d };
                match &before {
                    Some(b) if ready => self.note(|s, t| t.pressed(s, &host, &self.hidden(&spot.label), b, &now)),
                    _ => {}
                }
                if before.as_ref().is_some_and(|b| sites::same_page(b, &now)) { d } else { self.with_known(d, &tab, Some(now)) }
            }
            // It may have happened all the same.
            Err(d) if d.shown.error.as_deref() == Some("unavailable") => Done { shown: err("failed", Some("The browser did not say whether it worked. Read the page with tabs.get, and tell the user.")), ..d },
            Err(d) => d,
        }
    }

    /// Fills the fields one after the other. A list without such a line does not end it: its lines come
    /// back with the answer. Anything else that does not work ends it.
    fn fill(&mut self, fields: &[(Spot, Act)], changed: &str) -> Done {
        let target = fields.first().map(|f| f.0.target.clone()).unwrap_or_default();
        let host = fields.first().and_then(|f| address(&f.0.url).ok()).map(|a| a.host).unwrap_or_default();
        // The errors that stand there already, with what is in the field.
        let mut old = Vec::new();
        if let Some(o) = self.outline(&target) {
            old.extend(o.items.iter().filter(|i| i.state.error.is_some()).map(|i| (i.label.clone(), i.state.error.clone(), i.state.letters())));
            self.trail.lock().unwrap_or_else(|p| p.into_inner()).before(o);
        }
        let mut lines: HashMap<usize, Vec<String>> = HashMap::new();
        let mut end = None;
        for (i, (spot, act)) in fields.iter().enumerate() {
            let r = self.browse(self.with_tab(&spot.target), |b, c| match b.act(spot, act, c) {
                Err(Fail::NoOption(l)) => Ok(Err(l)),
                r => r.map(Ok),
            });
            let why = match r {
                Ok(Err(l)) => {
                    lines.insert(i, l);
                    continue;
                }
                Ok(Ok(Some((tab, false)))) if tab.url == spot.url => continue,
                Ok(Ok(_)) if i + 1 == fields.len() => continue,
                Ok(Ok(_)) => "the page went on to another one".to_string(),
                Err(d) => format!("{} {}", d.shown.error.unwrap_or_default(), d.full),
            };
            end = Some((i, why));
            break;
        }
        let done = &fields[..end.as_ref().map_or(fields.len(), |e| e.0)];
        // The page is asked, not the tool: a field can show a text that the page did not take.
        let gone = self.browse(self.with_tab(&target), |b, c| b.tab(&target, c)).map_or(true, |t| fields.iter().any(|f| f.0.url != t.url));
        let (mut rows, mut stale) = (Vec::new(), false);
        if !gone && !done.is_empty() {
            let l = match self.browse(self.with_tab(&target), |b, c| b.check(&target, done, c)) {
                Ok(l) => l,
                Err(d) => return Done { full: d.full, ..plain(err("failed", Some("The fields were filled, but it cannot be seen whether the page took them. Look with tabs.get, what=elements."))) },
            };
            let mut tried = Vec::new();
            for (i, ((spot, act), r)) in done.iter().zip(l).enumerate() {
                let r = if lines.contains_key(&i) { Some((NO_LINE, r.map(|x| x.1).unwrap_or_default())) } else { r };
                // The field has another text now and the same error as before: nobody knows yet whether it is wrong.
                let same = |s: &browser::State| old.iter().any(|o| o.0 == self.hidden(&spot.label) && o.1 == s.error && o.2.is_some() && s.letters().is_some() && o.2 != s.letters());
                if r.as_ref().is_some_and(|(why, s)| *why == browser::SHOWS_ERROR && same(s)) {
                    stale = true;
                    continue;
                }
                let text = match act {
                    Act::Type { text, .. } | Act::Pick { text, .. } => Some(text.as_str()),
                    _ => None,
                };
                let list = matches!(act, Act::Pick { .. } | Act::Type { list: true, .. });
                // What cannot be seen is no fact.
                if !r.as_ref().is_some_and(|x| x.0 == "cannot be seen") {
                    tried.push((self.hidden(&spot.label), text, list, r.is_none()));
                }
                let Some((why, state)) = r else { continue };
                let mut row = self.trouble(spot, why, &state);
                if let Some(l) = lines.get(&i).filter(|l| !l.is_empty()) {
                    // The local model wrote perhaps only a key: with the value it can choose a line at once.
                    if let Some(t) = text.filter(|_| !self.for_claude) {
                        row.0.push(("value".into(), Scalar::Text(t.into())));
                    }
                    row.0.push(("lines".into(), Scalar::Text(joined(l))));
                }
                rows.push(row);
            }
            let tried: Vec<_> = tried.iter().map(|(label, text, pick, ok)| sites::Tried { label, text: *text, pick: *pick, ok: *ok }).collect();
            if let Some(now) = self.outline(&target) {
                self.note(|s, t| t.filled(s, &host, &now, &tried));
            }
        }
        if let Some((i, why)) = end {
            let hint = format!("Field {} of {} in your list did not work. Those before it are filled{}, those after it are not. Look with tabs.get, what=elements, and go on from there.", i + 1, fields.len(), if rows.is_empty() { "" } else { ", but not those in data" });
            return Done { full: why, ..plain(Outcome { data: (!rows.is_empty()).then_some(Data::Rows(rows)), ..err("failed", Some(&hint)) }) };
        }
        if !rows.is_empty() {
            let list = if lines.is_empty() { "" } else { " Where data has lines, take one of them, word for word." };
            let hint = format!("{} of {} fields are filled. Those in data are not, or it cannot be seen: call page.fill again for these only, in the form that flags says.{list}", fields.len() - rows.len(), fields.len());
            return plain(Outcome { data: Some(Data::Rows(rows)), ..err("failed", Some(&hint)) });
        }
        let checked = match () {
            () if gone => "The page is another one now, so the fields could not be checked.",
            () if stale => "The page has the new text, but still shows its old error. Many pages look at it again only when the button is pressed: press it, then read the page.",
            () if fields.iter().any(|f| matches!(f.1, Act::Send { .. })) => "The page has the values. Whether it took the file cannot be seen: look for its name in the page.",
            () => "Every field was checked: the page has the values.",
        };
        plain(Outcome { changed: Some(changed.into()), hint: Some(format!("{checked} Nothing was sent yet. The page may show other fields now, or say that something is wrong: read it with tabs.get.")), ..blank(true) })
    }

    pub fn search_host(&self) -> String {
        if self.searx.is_some() {
            return "Google, DuckDuckGo and other search sites, asked by SearXNG on this computer".into();
        }
        self.browser.as_ref().map(|b| b.lock().unwrap_or_else(|p| p.into_inner()).search_host()).unwrap_or_default()
    }

    fn search(&mut self, words: &str, limit: usize) -> Done {
        if let Some(s) = &self.searx {
            let r = s.lock().unwrap_or_else(|p| p.into_inner()).find(words, &self.cancel);
            search::stop_when_quiet(s);
            return match r {
                Ok(f) => {
                    let mut d = self.hits(&f.hits, limit);
                    if !f.silent.is_empty() {
                        d.full += &format!("\nno answer from: {}", f.silent.join("; "));
                    }
                    if f.hits.is_empty() {
                        d.shown = if f.silent.is_empty() { err("not_found", Some("No results. Try other words, or tell the user.")) } else { err("unavailable", Some("Some search sites did not answer and the others found nothing. This does not mean that nothing exists. Tell the user.")) };
                    }
                    d
                }
                Err(Broken::Cancelled) => plain(err("unavailable", Some("The user stopped it."))),
                Err(e) => Done { full: format!("{e:?}"), ..plain(err("unavailable", Some("The search program does not work now. Do not search again; tell the user."))) },
            };
        }
        let (page, hits) = match self.browse(self.here(), |b, c| b.find(words, c)) {
            Ok(x) => x,
            Err(d) => return d,
        };
        if hits.is_empty() {
            let hint = match page.status {
                Some(s) if s >= 400 => format!("The search page answered with error {s}. Tell the user."),
                _ => "The search page shows no list of results. Read its tab (see data) with tabs.get, or try other words.".into(),
            };
            let data = self.tab_rows(std::slice::from_ref(&page.tab));
            return Done { shown: Outcome { data: Some(data), ..err("not_found", Some(&hint)) }, full: String::new(), policy: "allow", wish: None, to_claude: None };
        }
        self.hits(&hits, limit)
    }

    fn hits(&self, hits: &[browser::Hit], limit: usize) -> Done {
        let full = record(hits, |h| format!("{}\t{}\t{}", h.title, h.url, h.snippet), false);
        let cell = |k: &str, v: &str| (k.to_string(), Scalar::Text(cut(v)));
        // An address that is cut would lead to another page.
        let rows = hits.iter().take(limit).map(|h| Ordered(vec![cell("title", &h.title), ("url".into(), Scalar::Text(h.url.clone())), cell("snippet", &h.snippet)])).collect();
        Done { shown: Outcome { data: Some(Data::Rows(rows)), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None }
    }

    /// Opens a page. Whether the user has to be asked before is decided by the caller.
    pub fn open_page(&mut self, url: &str) -> Done {
        let p = match self.browse(self.here(), |b, c| b.open(url, c)) {
            Ok(p) => p,
            Err(d) => return d,
        };
        let host = |u: &str| browser::address(u).map(|a| a.host).unwrap_or_default();
        let hint = match p.status {
            Some(s) if s >= 400 => Some(format!("The site answered with error {s}, so this is not the page that was asked for. {}", if [401, 403, 429, 503].contains(&s) { HINT_OWN } else { "Tell the user." })),
            _ if host(url).trim_start_matches("www.") != host(&p.tab.url).trim_start_matches("www.") => Some("The site led on to another site; see url. Tell the user which one.".to_string()),
            _ => None,
        };
        let data = self.tab_rows(std::slice::from_ref(&p.tab));
        let full = format!("{} {}\n{}", p.status.unwrap_or(0), p.tab.url, p.tab.title);
        let d = Done { shown: Outcome { changed: Some(format!("opened {url}")), data: Some(data), hint, ..blank(true) }, full, policy: "allow: the address is in the request", wish: None, to_claude: None };
        if p.status.is_some_and(|s| s >= 400) { d } else { self.with_known(d, &p.tab, None) }
    }

    /// The newest files in the allowed folders, for the state summary: handle, path, time.
    pub fn recent(&mut self, n: usize) -> Vec<(String, String, String)> {
        let mut es: Vec<Entry> = Vec::new();
        for b in self.guard.roots() {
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
        Done { shown: Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) }, full, policy: "allow", wish: None, to_claude: None }
    }
}

/// The address of `web.open`, or why it is not opened.
pub fn web_address(args: &[(String, String)]) -> Result<Address, Done> {
    let a = browser::address(arg(args, "url").unwrap_or("")).map_err(|h| plain(err("invalid_arg", Some(h))))?;
    if a.private() { Err(Done { policy: "blocked: this PC or the home network", ..plain(err("blocked", Some(HINT_PRIVATE))) }) } else { Ok(a) }
}

/// Only words of ours: Claude gets them too.
pub const HINT_ASK_FIRST: &str = "One of these fields is about a visa or work permit, pay or health. Only the user can answer that. Do not work it out from other data. Ask the user with ask, in the words of the field, or use a saved value for exactly this; then fill it in.";
pub const HINT_OTHER_KEY: &str = "One of these saved values is the answer to another question than its field asks. Nothing was filled in. Use the value that was saved for exactly this field, else ask the user.";

/// A field that the service never fills in.
pub const HINT_USER_ONLY: &str = "This field is for a password, a code or card data. The assistant may not fill it in; the user has to do it in the browser window. Tell the user.";

/// The lines of a list as one text.
fn joined(l: &[String]) -> String {
    let more = if l.len() > MAX_ELEMENTS { format!(" | ({} more)", l.len() - MAX_ELEMENTS) } else { String::new() };
    l.iter().take(MAX_ELEMENTS).map(|x| cut(x)).collect::<Vec<_>>().join(" | ") + &more
}

fn cut(s: &str) -> String {
    s.chars().take(MAX_CHARS).collect()
}

/// `start`, from 1.
pub fn first(args: &[(String, String)]) -> usize {
    arg(args, "start").and_then(|s| s.trim().parse().ok()).unwrap_or(1).max(1)
}

/// The lines that `match`, `start` and `limit` pick, and how many come after them. `None` = no match.
pub fn part(text: &str, args: &[(String, String)]) -> Option<(String, Option<u32>)> {
    part_of(text, args, MAX_LINES, usize::MAX)
}

/// How many of these lengths fit into `room`, but at least one.
fn fitting(lengths: impl Iterator<Item = usize>, room: usize) -> usize {
    let mut sum = 0;
    lengths.take_while(|n| { sum += n; sum <= room }).count().max(1)
}

fn part_of(text: &str, args: &[(String, String)], most: usize, room: usize) -> Option<(String, Option<u32>)> {
    let pick = arg(args, "match").map(str::to_lowercase);
    let lines: Vec<&str> = text.lines().filter(|l| pick.as_ref().is_none_or(|m| l.to_lowercase().contains(m))).collect();
    if lines.is_empty() && pick.is_some() {
        return None;
    }
    let start = first(args) - 1;
    let limit = arg(args, "limit").and_then(|s| s.parse().ok()).unwrap_or(most).clamp(1, most);
    let mut shown: Vec<String> = lines.iter().skip(start).take(limit).map(|l| cut(l)).collect();
    shown.truncate(fitting(shown.iter().map(|l| l.chars().count() + 1), room));
    let more = lines.len().saturating_sub(start + shown.len());
    Some((shown.join("\n"), (more > 0).then_some(more as u32)))
}

/// When no line has the words of `match` as they stand: the lines that have all of them, or else
/// those with the word that is rarest on the page.
pub fn near(text: &str, find: &str) -> Option<(String, Option<u32>)> {
    let words = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let lines: Vec<(&str, Vec<String>)> = text.lines().map(|l| (l, words(l))).collect();
    let find = words(find);
    let with = |f: &dyn Fn(&Vec<String>) -> bool| lines.iter().filter(|(_, ws)| f(ws)).map(|(l, _)| *l).collect::<Vec<_>>();
    let all = with(&|ws| !find.is_empty() && find.iter().all(|w| ws.contains(w)));
    let l = if all.is_empty() { find.iter().map(|w| with(&|ws| ws.contains(w))).filter(|l| !l.is_empty()).min_by_key(Vec::len)? } else { all };
    let shown: Vec<String> = l.iter().take(MAX_LINES).map(|l| cut(l)).collect();
    let more = l.len() - shown.len();
    Some((shown.join("\n"), (more > 0).then_some(more as u32)))
}

/// Paragraphs of a document are one long line each; a line of a result is cut after `MAX_CHARS`.
pub fn fold(t: &str) -> String {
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

#[cfg(test)]
mod page_limits {
    use super::*;

    #[test]
    fn a_part_ends_where_the_room_ends() {
        let t = (1..=400).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let n = |args: &[(String, String)], most, room| part_of(&t, args, most, room).map(|(s, more)| (s.lines().count(), more)).unwrap();
        assert_eq!(n(&[], CLAUDE_LINES, CLAUDE_CHARS), (300, Some(100)));
        assert_eq!(n(&[("start".into(), "301".into())], CLAUDE_LINES, CLAUDE_CHARS), (100, None));
        assert_eq!((n(&[], CLAUDE_LINES, 14), n(&[], CLAUDE_LINES, 1)), ((2, Some(398)), (1, Some(399))));
        assert_eq!(part(&t, &[]).unwrap().1, Some(350));
    }
}
