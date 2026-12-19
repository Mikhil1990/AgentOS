//! Real backend: builds a case's fixture in a fresh container of the test image and runs `real`
//! steps there (D30, 06 "Real or simulated"). The approval policy of 04 runs here too, because the
//! OS decides, not the model (D24). Docker is driven with `std::process::Command` (D49).

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};

use crate::case::{Case, Data, FixtureItem, FixtureKind, LastAction, OrNone, Ordered, Outcome, Policy, Scalar, ToolList};
use crate::vocab::Vocab;

pub const IMAGE: &str = "agentos-fedora-test:45";
const HOME: &str = "/home/mikhil";
const ZONE: &str = "Asia/Kolkata";
const SHELL_TIMEOUT_S: u32 = 30;
const SPARSE_FROM: u64 = 64_000_000;

const HINT_PATH: &str = "Typed file actions only work in the home folder. Use shell.run for system paths.";
const HINT_SYSTEM: &str = "The system does not allow this. Tell the user, or use suggest.";
const HINT_SHELL: &str = "The system does not allow this command. Tell the user, or use suggest.";

// ---------- container ----------

pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// A running container of the test image. Removed when dropped.
pub struct Container {
    name: String,
}

impl Container {
    pub fn start(tag: &str) -> Result<Container, String> {
        let safe: String = tag.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
        let name = format!("agentos-eval-{safe}-{}", std::process::id());
        let o = Command::new("docker")
            .args(["run", "-d", "--rm", "--network", "none", "-e", &format!("TZ={ZONE}"), "--name", &name, IMAGE, "sleep", "infinity"])
            .output()
            .map_err(|e| format!("docker run: {e}"))?;
        if !o.status.success() {
            return Err(format!("docker run: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(Container { name })
    }

    /// Run a bash script as the user, in the home folder.
    pub fn sh(&self, script: &str) -> Result<Out, String> {
        let mut child = Command::new("docker")
            .args(["exec", "-i", &self.name, "bash", "-s"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("docker exec: {e}"))?;
        child.stdin.take().ok_or("docker exec: no stdin")?.write_all(script.as_bytes()).map_err(|e| format!("docker exec: {e}"))?;
        let o = child.wait_with_output().map_err(|e| format!("docker exec: {e}"))?;
        Ok(Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        })
    }

    /// Start a background process as the user (fixture `process`). It stops with the container.
    fn spawn(&self, command: &str) -> Result<(), String> {
        let o = Command::new("docker")
            .args(["exec", "-d", &self.name, "bash", "-c", &format!("cd ~ && exec {command}")])
            .output()
            .map_err(|e| format!("docker exec -d: {e}"))?;
        if o.status.success() { Ok(()) } else { Err(format!("docker exec -d: {}", String::from_utf8_lossy(&o.stderr).trim())) }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("docker").args(["rm", "-f", &self.name]).output();
    }
}

// ---------- fixture ----------

/// Build the fixture: folders, files (`content`, or a sparse file of `size`), archives, then
/// times (`touch -d`, after everything exists), then processes.
pub fn build_fixture(c: &Container, items: &[FixtureItem]) -> Result<(), String> {
    let mut s = String::from("set -e\n");
    let mut touches: Vec<String> = Vec::new();
    let mut media = false;
    for it in items {
        if it.kind == FixtureKind::Process {
            continue;
        }
        let raw = it.path.as_deref().ok_or("fixture item has no path")?;
        let p = expand(raw);
        let sudo = if in_home(&p) { "" } else { "sudo " };
        media |= p.starts_with("/run/media/");
        let q = sq(&p);
        match it.kind {
            FixtureKind::Folder => s += &format!("{sudo}mkdir -p {q}\n"),
            FixtureKind::File => {
                s += &format!("{sudo}mkdir -p \"$(dirname {q})\"\n");
                if let Some(text) = &it.content {
                    s += &format!("printf '%s' {} | base64 -d | {sudo}tee {q} >/dev/null\n", sq(&b64_encode(text.as_bytes())));
                } else if let Some(size) = &it.size {
                    // Real zero bytes, so `du` sees the size; sparse only for big files.
                    let n = parse_size(size)?;
                    s += &if n <= SPARSE_FROM {
                        format!("head -c {n} /dev/zero | {sudo}tee {q} >/dev/null\n")
                    } else {
                        format!("{sudo}truncate -s {n} {q}\n")
                    };
                } else {
                    s += &format!("{sudo}touch {q}\n");
                }
            }
            FixtureKind::Archive => {
                let members = it.members.as_deref().unwrap_or_default();
                let mut tops: Vec<&str> = members.iter().map(|m| m.split('/').next().unwrap_or(m)).collect();
                tops.dedup();
                s += "d=$(mktemp -d)\n";
                for m in members {
                    s += &format!("mkdir -p \"$d/$(dirname {0})\" && : > \"$d/\"{0}\n", sq(m));
                }
                s += &format!("mkdir -p \"$(dirname {q})\"\n");
                let tops: Vec<String> = tops.iter().map(|t| sq(t)).collect();
                let tops = tops.join(" ");
                s += &match archive_kind(&p) {
                    Some("zip") => format!("(cd \"$d\" && zip -qr {q} {tops})\n"),
                    Some(flag) => format!("tar -C \"$d\" -c{flag}f {q} {tops}\n"),
                    None => return Err(format!("archive {raw}: unknown extension")),
                };
            }
            FixtureKind::Process => {}
        }
        if let Some(m) = &it.modified {
            touches.push(format!("{sudo}touch -h -d {} {q}\n", sq(m)));
        }
    }
    if media {
        s += "sudo chown -R mikhil:mikhil /run/media/mikhil\n";
    }
    s.extend(touches);
    let o = c.sh(&s)?;
    if o.code != 0 {
        return Err(format!("fixture: {}", o.stderr.trim()));
    }
    let procs: Vec<&str> = items.iter().filter(|i| i.kind == FixtureKind::Process).filter_map(|i| i.command.as_deref()).collect();
    for cmd in &procs {
        c.spawn(cmd)?;
    }
    if !procs.is_empty() {
        c.sh("sleep 1")?; // let CPU use show in ps
    }
    Ok(())
}

/// `z`, `J`, `` (plain tar) or `zip`, by file extension.
fn archive_kind(p: &str) -> Option<&'static str> {
    let p = p.to_lowercase();
    if p.ends_with(".zip") {
        Some("zip")
    } else if p.ends_with(".tar.gz") || p.ends_with(".tgz") {
        Some("z")
    } else if p.ends_with(".tar.xz") {
        Some("J")
    } else if p.ends_with(".tar") {
        Some("")
    } else {
        None
    }
}

// ---------- the OS side of one case ----------

#[derive(Debug, Clone)]
enum UndoOp {
    /// A move: undo moves `now` back to `orig`.
    Move { orig: String, now: String },
    /// A delete: undo moves the trashed file back.
    Trash { orig: String, trashed: String },
    /// Something new was made: undo removes it.
    Remove { paths: Vec<String> },
    /// A file was written or edited: undo puts the backup back (or removes the file if it was new).
    Restore { path: String, backup: Option<String> },
    /// A shell command changed the home folder: undo restores the snapshot.
    Snapshot { dir: String },
}

#[derive(Debug, Clone)]
struct UndoEntry {
    op: UndoOp,
    risky: bool,
}

enum Decision {
    Allow,
    Ask,
    Deny(&'static str),
}

pub struct Os<'a> {
    /// None for a case with no real step: real reads off the path then get `not_found`.
    c: Option<Container>,
    vocab: &'a Vocab,
    case: &'a Case,
    /// Handle → what it stands for: an absolute path, or `pid:N` for a process.
    handles: Vec<(String, String)>,
    labels: HashMap<String, String>,
    next: HashMap<char, u32>,
    journal: HashMap<String, UndoEntry>,
    waiting: HashMap<String, (String, Vec<(String, String)>)>,
    backups: u32,
    pub offered: Vec<String>,
}

fn blank(ok: bool) -> Outcome {
    Outcome { ok, error: None, changed: None, undo: None, data: None, text: None, more: None, approval: None, hint: None, for_action: None }
}

fn err(code: &str, hint: Option<String>) -> Outcome {
    Outcome { error: Some(code.into()), hint, ..blank(false) }
}

fn changed(text: String, undo: Option<String>) -> Outcome {
    Outcome { changed: Some(text), undo, ..blank(true) }
}

fn arg<'b>(args: &'b [(String, String)], k: &str) -> Option<&'b str> {
    args.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

impl<'a> Os<'a> {
    /// Load handles and undo entries from the state; with `container`, start one and build the fixture.
    pub fn start(case: &'a Case, vocab: &'a Vocab, container: bool) -> Result<Os<'a>, String> {
        let c = if container {
            let c = Container::start(&case.id)?;
            build_fixture(&c, case.fixture.as_deref().unwrap_or_default())?;
            Some(c)
        } else {
            None
        };
        let mut os = Os {
            c,
            vocab,
            case,
            handles: Vec::new(),
            labels: HashMap::new(),
            next: HashMap::new(),
            journal: HashMap::new(),
            waiting: HashMap::new(),
            backups: 0,
            offered: case.offered.clone(),
        };
        os.load_state();
        Ok(os)
    }

    fn load_state(&mut self) {
        let st = &self.case.state;
        let mut words: Vec<String> = Vec::new();
        for f in &st.recent_files {
            self.handles.push((f.h.clone(), norm(&expand(&f.path))));
            words.push(f.h.clone());
        }
        words.extend(st.windows.iter().map(|w| w.h.clone()));
        words.extend(st.pending.iter().map(|p| p.h.clone()));
        if let OrNone::Some(a) = &st.active {
            words.push(a.h.clone());
        }
        for la in &st.last_actions {
            if let LastAction::Agent(a) = la {
                words.push(a.result.clone());
                words.extend(a.args.0.iter().map(|(_, v)| v.to_string()));
                self.seed_undo(a);
            }
        }
        for w in &words {
            for tok in w.split(|c: char| !c.is_ascii_alphanumeric()) {
                if let Some((p, n)) = handle_parts(tok) {
                    let e = self.next.entry(p).or_insert(1);
                    *e = (*e).max(n + 1);
                }
            }
        }
    }

    /// The journal holds entries from before the case: rebuilt from `last actions` (undo-apply cases).
    fn seed_undo(&mut self, a: &crate::case::AgentAction) {
        let Some(u) = a.result.split(|c: char| c == ',' || c == ' ').find_map(|t| t.strip_prefix("undo=")) else { return };
        let get = |k: &str| a.args.get(k).map(|v| v.to_string());
        let op = match a.action.as_str() {
            "files.move" => {
                let (Some(s), Some(d)) = (get("source"), get("dest")) else { return };
                let orig = norm(&expand(&s));
                let now = if d.ends_with('/') { format!("{}/{}", norm(&expand(&d)), basename(&orig)) } else { norm(&expand(&d)) };
                UndoOp::Move { orig, now }
            }
            "files.delete" => {
                let Some(f) = get("file") else { return };
                let orig = norm(&expand(&f));
                UndoOp::Trash { trashed: format!("{HOME}/.local/share/Trash/files/{}", basename(&orig)), orig }
            }
            _ => return,
        };
        let risky = self.vocab.actions.get(&a.action).is_some_and(|x| x.kind == "risky");
        self.journal.insert(u.to_string(), UndoEntry { op, risky });
    }

    fn cont(&self) -> Result<&Container, String> {
        self.c.as_ref().ok_or_else(|| "this case has no container".to_string())
    }

    /// Learn handles from a result the case scripts (sim steps), so later handles and matching agree.
    pub fn learn(&mut self, r: &Outcome) {
        let mut words: Vec<String> = [r.undo.clone(), r.approval.clone(), r.changed.clone()].into_iter().flatten().collect();
        if let Some(Data::Rows(rows)) = &r.data {
            for row in rows {
                if let (Some(h), Some(p)) = (row.get("h"), row.get("path")) {
                    let (h, p) = (h.to_string(), norm(&expand(&p.to_string())));
                    if !self.handles.iter().any(|(x, _)| *x == h) {
                        self.handles.push((h.clone(), p));
                    }
                }
                words.extend(row.get("h").map(|h| h.to_string()));
            }
        }
        for w in &words {
            for tok in w.split(|c: char| !c.is_ascii_alphanumeric()) {
                if let Some((p, n)) = handle_parts(tok) {
                    let e = self.next.entry(p).or_insert(1);
                    *e = (*e).max(n + 1);
                }
            }
        }
    }

    /// Two values of a resource argument are the same when they name the same path (a handle and its path, `~` and `/home/…`).
    pub fn same_resource(&self, a: &str, b: &str) -> bool {
        a == b || self.resolve(a) == self.resolve(b)
    }

    fn alloc(&mut self, prefix: char) -> String {
        let n = self.next.entry(prefix).or_insert(1);
        let h = format!("{prefix}{n}");
        *n += 1;
        h
    }

    /// The handle of a path or process, or a new one.
    fn handle_for(&mut self, prefix: char, key: &str) -> String {
        if let Some((h, _)) = self.handles.iter().find(|(h, k)| k == key && h.starts_with(prefix)) {
            return h.clone();
        }
        let h = self.alloc(prefix);
        self.handles.push((h.clone(), key.to_string()));
        h
    }

    /// A resource argument → absolute path (handle or path; trailing `/` removed).
    fn resolve(&self, v: &str) -> String {
        match self.handles.iter().find(|(h, _)| h == v) {
            Some((_, k)) => k.clone(),
            None => norm(&expand(v)),
        }
    }

    /// How a `changed` text names a resource: its handle if it has one, else the path.
    fn name_of(&self, abs: &str, dir: bool) -> String {
        match self.handles.iter().find(|(h, k)| k == abs && h.starts_with('f')) {
            Some((h, _)) => h.clone(),
            None => shown(abs, dir),
        }
    }

    fn repoint(&mut self, from: &str, to: &str) {
        for (_, k) in self.handles.iter_mut() {
            if k == from {
                *k = to.to_string();
            }
        }
    }

    // ----- policy (04) -----

    fn policy(&self, action: &str, args: &[(String, String)]) -> Decision {
        let kind = self.vocab.actions.get(action).map(|a| a.kind.as_str()).unwrap_or("");
        if action == "shell.run" {
            return if hard_blocked(arg(args, "command").unwrap_or("")) { Decision::Deny(HINT_SHELL) } else { Decision::Ask };
        }
        if action.starts_with("files.") {
            for (k, v) in args {
                if ["file", "source", "dest", "folder", "path"].contains(&k.as_str()) && !allowed_path(&self.resolve(v)) {
                    return Decision::Deny(HINT_PATH);
                }
            }
        }
        if action == "processes.close" && self.system_process(arg(args, "process").unwrap_or("")) {
            return Decision::Deny(HINT_SYSTEM);
        }
        if action == "undo.apply" && arg(args, "undo_id").and_then(|u| self.journal.get(u)).is_some_and(|e| e.risky) {
            return Decision::Ask;
        }
        if kind == "risky" || (self.case.policy == Policy::Strict && kind.starts_with("change")) {
            return Decision::Ask;
        }
        Decision::Allow
    }

    fn system_process(&self, v: &str) -> bool {
        if let Some(label) = self.labels.get(v) {
            return !label.starts_with("mikhil\t");
        }
        let name = v.rsplit('/').next().unwrap_or(v);
        name.starts_with("systemd")
            || ["init", "kthreadd", "dbus-daemon", "dbus-broker", "NetworkManager", "polkitd", "auditd", "gdm", "sshd", "Xwayland", "cosmic-comp"]
                .contains(&name)
    }

    // ----- calls -----

    /// One call from the model. Policy first: `blocked`, `needs_approval`, or the action runs.
    pub fn call(&mut self, action: &str, args: &[(String, String)]) -> Result<Outcome, String> {
        match self.policy(action, args) {
            Decision::Deny(h) => Ok(err("blocked", Some(h.into()))),
            Decision::Ask => {
                let p = self.alloc('p');
                self.waiting.insert(p.clone(), (action.to_string(), args.to_vec()));
                Ok(Outcome { approval: Some(p), hint: Some("auto".into()), ..err("needs_approval", None) })
            }
            Decision::Allow => self.run(action, args),
        }
    }

    /// The user's answer to an approval: the late result (`for`, `approval`, then the real result or `denied`).
    pub fn answer(&mut self, approval: &str, yes: bool) -> Result<Outcome, String> {
        let (action, args) = self.waiting.remove(approval).ok_or(format!("no approval {approval} is waiting"))?;
        let mut r = if yes { self.run(&action, &args)? } else { err("denied", Some("auto".into())) };
        r.for_action = Some(action);
        r.approval = Some(approval.to_string());
        Ok(r)
    }

    /// `check.final`: exit code of the test, run as the user in the home folder.
    pub fn final_test(&self, test: &str) -> Result<i32, String> {
        // As the script itself, not `bash -c`: a test such as `! pgrep -f name` must not match its own command line.
        Ok(self.cont()?.sh(&format!("cd ~\n{test}\n"))?.code)
    }

    fn run(&mut self, action: &str, args: &[(String, String)]) -> Result<Outcome, String> {
        let undoable = self.vocab.actions.get(action).is_some_and(|a| a.undo.starts_with("yes"));
        let risky = self.vocab.actions.get(action).is_some_and(|a| a.kind == "risky");
        if self.c.is_none() && action != "tools.find" {
            return Ok(err("not_found", None));
        }
        let (mut out, op) = match action {
            "files.find" => (self.files_find(args)?, None),
            "files.get" => (self.files_get(args)?, None),
            "files.read" => (self.files_read(args)?, None),
            "files.create" => self.files_create(args)?,
            "files.write" => self.files_write(args)?,
            "files.edit" => self.files_edit(args)?,
            "files.move" | "files.copy" => self.files_move_copy(action == "files.move", args)?,
            "files.compress" => self.files_compress(args)?,
            "files.extract" => self.files_extract(args)?,
            "files.delete" => self.files_delete(args)?,
            "undo.apply" => (self.undo_apply(args)?, None),
            "system.get" => (self.system_get(args)?, None),
            "processes.find" => (self.processes_find(args)?, None),
            "processes.close" => (self.processes_close(args)?, None),
            "tools.find" => (self.tools_find(args), None),
            "shell.run" => self.shell_run(args)?,
            _ => (err("unavailable", Some(format!("{action} is not available now. Try another tool, or use tools.find."))), None),
        };
        if let (Some(op), true) = (op, undoable && out.ok) {
            let u = self.alloc('u');
            self.journal.insert(u.clone(), UndoEntry { op, risky });
            out.undo = Some(u);
        }
        Ok(out)
    }

    fn not_found(&self, what: &str, domain: &str) -> Outcome {
        err("not_found", Some(format!("No match for {what}. Try {domain}.find with fewer words, or ask the user.")))
    }

    // ----- files -----

    fn entries(&self, script: &str) -> Result<Option<Vec<Entry>>, String> {
        let s = format!(
            "entry() {{ p=$1; if [ -d \"$p\" ]; then t=d; s=$(du -sb \"$p\" | cut -f1); else t=f; s=$(stat -c %s \"$p\"); fi; \
             printf '%s\\t%s\\t%s\\t%s\\n' \"$t\" \"$s\" \"$(stat -c %y \"$p\")\" \"$p\"; }}\n{script}"
        );
        let o = self.cont()?.sh(&s)?;
        if o.code == 3 {
            return Ok(None);
        }
        if o.code != 0 {
            return Err(format!("listing: {}", o.stderr.trim()));
        }
        Ok(Some(
            o.stdout
                .lines()
                .filter_map(|l| {
                    let mut f = l.splitn(4, '\t');
                    let (t, s, m, p) = (f.next()?, f.next()?, f.next()?, f.next()?);
                    Some(Entry { dir: t == "d", size: s.parse().unwrap_or(0), modified: m.to_string(), path: p.to_string() })
                })
                .collect(),
        ))
    }

    fn rows(&mut self, entries: &[Entry]) -> Vec<Ordered<Scalar>> {
        entries
            .iter()
            .map(|e| {
                let h = self.handle_for('f', &e.path);
                Ordered(vec![
                    ("h".into(), Scalar::Text(h)),
                    ("path".into(), Scalar::Text(shown(&e.path, e.dir))),
                    ("type".into(), Scalar::Text(if e.dir { "folder" } else { "file" }.into())),
                    ("size".into(), Scalar::Text(fmt_size(e.size))),
                    ("modified".into(), Scalar::Text(fmt_time(&e.modified))),
                ])
            })
            .collect()
    }

    fn files_find(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let query = arg(args, "query").unwrap_or("*");
        let base = arg(args, "folder").map(|f| self.resolve(f)).unwrap_or_else(|| HOME.to_string());
        let find = if query == "*" {
            format!("find {} -mindepth 1 -maxdepth 1 -not -name '.*' -print0", sq(&base))
        } else {
            format!("find {} -mindepth 1 -not -path '*/.*' -iname {} -print0", sq(&base), sq(&format!("*{}*", glob_escape(query))))
        };
        let script = format!("[ -d {} ] || exit 3\n{find} | while IFS= read -r -d '' p; do entry \"$p\"; done", sq(&base));
        let Some(mut es) = self.entries(&script)? else { return Ok(self.not_found("folder", "files")) };
        if let Some(t) = arg(args, "type").filter(|t| *t != "any") {
            es.retain(|e| file_type_is(e, t));
        }
        match arg(args, "sort").unwrap_or("modified") {
            "name" => es.sort_by(|a, b| a.path.cmp(&b.path)),
            "size" => es.sort_by(|a, b| b.size.cmp(&a.size).then(a.path.cmp(&b.path))),
            // Newest first, to the minute as shown; same minute → by name.
            _ => es.sort_by(|a, b| fmt_time(&b.modified).cmp(&fmt_time(&a.modified)).then(a.path.cmp(&b.path))),
        }
        if es.is_empty() {
            return Ok(self.not_found("query", "files"));
        }
        let limit: usize = arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(10);
        let more = es.len().saturating_sub(limit);
        es.truncate(limit);
        let rows = self.rows(&es);
        Ok(Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) })
    }

    fn files_get(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let p = self.resolve(arg(args, "file").unwrap_or(""));
        let Some(es) = self.entries(&format!("[ -e {0} ] || exit 3\nentry {0}", sq(&p)))? else { return Ok(self.not_found("file", "files")) };
        let rows = self.rows(&es);
        Ok(Outcome { data: Some(Data::Rows(rows)), ..blank(true) })
    }

    fn files_read(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let p = self.resolve(arg(args, "file").unwrap_or(""));
        let o = self.cont()?.sh(&format!(
            "f={}; [ -f \"$f\" ] || exit 3\n[ \"$(tr -d '\\000' < \"$f\" | wc -c)\" = \"$(wc -c < \"$f\")\" ] || exit 4\ncat \"$f\"",
            sq(&p)
        ))?;
        match o.code {
            0 => {}
            3 => return Ok(self.not_found("file", "files")),
            4 => return Ok(err("invalid_arg", Some("file must be one of: a text, PDF or office file.".into()))),
            _ => return Err(format!("files.read: {}", o.stderr.trim())),
        }
        let pick = arg(args, "match");
        let lines: Vec<&str> = o.stdout.lines().filter(|l| pick.is_none_or(|m| l.contains(m))).collect();
        let start = arg(args, "start").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1) - 1;
        let limit = arg(args, "limit").and_then(|s| s.parse().ok()).unwrap_or(50);
        let shown: Vec<String> = lines.iter().skip(start).take(limit).map(|l| l.chars().take(160).collect()).collect();
        let more = lines.len().saturating_sub(start + shown.len());
        Ok(Outcome { text: Some(shown.join("\n")), more: (more > 0).then_some(more as u32), ..blank(true) })
    }

    fn files_create(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let raw = arg(args, "path").unwrap_or("");
        let folder = arg(args, "type") == Some("folder") || (arg(args, "type").is_none() && raw.ends_with('/'));
        let p = self.resolve(raw);
        let make = if folder {
            "mkdir \"$p\"".to_string()
        } else {
            format!("printf '%s' {} | base64 -d > \"$p\"", sq(&b64_encode(arg(args, "content").unwrap_or("").as_bytes())))
        };
        let o = self.cont()?.sh(&format!("p={}; [ -e \"$p\" ] && exit 5; [ -d \"$(dirname \"$p\")\" ] || exit 3\n{make}", sq(&p)))?;
        Ok(match o.code {
            0 => (changed(format!("created {}", shown(&p, folder)), None), Some(UndoOp::Remove { paths: vec![p] })),
            3 => (self.not_found("path", "files"), None),
            5 => (conflict(&format!("{} already exists", shown(&p, folder)), "path"), None),
            _ => return Err(format!("files.create: {}", o.stderr.trim())),
        })
    }

    fn backup_path(&mut self) -> String {
        self.backups += 1;
        format!("/tmp/agentos-undo/b{}", self.backups)
    }

    fn files_write(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let p = self.resolve(arg(args, "file").unwrap_or(""));
        let redirect = if arg(args, "mode") == Some("append") { ">>" } else { ">" };
        let b = self.backup_path();
        let o = self.cont()?.sh(&format!(
            "f={}; b={}; [ -d \"$(dirname \"$f\")\" ] || exit 3; [ -d \"$f\" ] && exit 4\n\
             mkdir -p /tmp/agentos-undo; e=0; [ -e \"$f\" ] && {{ cp -a \"$f\" \"$b\"; e=1; }}\n\
             printf '%s' {} | base64 -d {redirect} \"$f\"; echo $e",
            sq(&p),
            sq(&b),
            sq(&b64_encode(arg(args, "content").unwrap_or("").as_bytes()))
        ))?;
        Ok(match o.code {
            0 => {
                let backup = (o.stdout.trim() == "1").then_some(b);
                (changed(format!("wrote {}", shown(&p, false)), None), Some(UndoOp::Restore { path: p, backup }))
            }
            3 => (self.not_found("file", "files"), None),
            4 => (err("invalid_arg", Some("file must be one of: a file, not a folder.".into())), None),
            _ => return Err(format!("files.write: {}", o.stderr.trim())),
        })
    }

    fn files_edit(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let p = self.resolve(arg(args, "file").unwrap_or(""));
        let b = self.backup_path();
        let py = "import sys, base64, shutil, os\n\
                  f, b = sys.argv[1], sys.argv[2]\n\
                  find, rep = (base64.b64decode(x).decode() for x in sys.argv[3:5])\n\
                  try:\n    t = open(f, encoding='utf-8').read()\nexcept (FileNotFoundError, IsADirectoryError):\n    sys.exit(3)\n\
                  n = t.count(find)\n\
                  if n == 0: sys.exit(6)\n\
                  if n > 1:\n    print(n); sys.exit(7)\n\
                  os.makedirs(os.path.dirname(b), exist_ok=True); shutil.copy2(f, b)\n\
                  open(f, 'w', encoding='utf-8').write(t.replace(find, rep, 1))\n";
        let o = self.cont()?.sh(&format!(
            "python3 - {} {} {} {} <<'AGENTOS_PY'\n{py}AGENTOS_PY",
            sq(&p),
            sq(&b),
            sq(&b64_encode(arg(args, "find").unwrap_or("").as_bytes())),
            sq(&b64_encode(arg(args, "replace").unwrap_or("").as_bytes()))
        ))?;
        Ok(match o.code {
            0 => (changed(format!("replaced 1 match in {}", self.name_of(&p, false)), None), Some(UndoOp::Restore { path: p, backup: Some(b) })),
            3 => (self.not_found("file", "files"), None),
            6 => (self.not_found("find", "files"), None),
            7 => (err("ambiguous", None), None),
            _ => return Err(format!("files.edit: {}", o.stderr.trim())),
        })
    }

    fn files_move_copy(&mut self, is_move: bool, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let src = self.resolve(arg(args, "source").unwrap_or(""));
        let raw_dest = arg(args, "dest").unwrap_or("");
        let dest = self.resolve(raw_dest);
        let into = if raw_dest.ends_with('/') || self.handles.iter().any(|(h, _)| h == raw_dest) { "1" } else { "0" };
        let verb = if is_move { "mv --" } else { "cp -a --" };
        let o = self.cont()?.sh(&format!(
            "s={}; d={}; [ -e \"$s\" ] || exit 3\n\
             if [ {into} = 1 ] || [ -d \"$d\" ]; then t=\"$d/$(basename \"$s\")\"; else t=\"$d\"; fi\n\
             [ -d \"$(dirname \"$t\")\" ] || exit 3\n\
             [ -d \"$s\" ] && k=d || k=f\n\
             [ -e \"$t\" ] && {{ printf '%s\\t%s' \"$k\" \"$t\"; exit 5; }}\n\
             {verb} \"$s\" \"$t\" && printf '%s\\t%s' \"$k\" \"$t\"",
            sq(&src),
            sq(&dest)
        ))?;
        let (k, t) = o.stdout.split_once('\t').map(|(k, t)| (k == "d", t.to_string())).unwrap_or((false, String::new()));
        Ok(match o.code {
            0 => {
                let who = self.name_of(&src, k);
                let text = format!("{} {who} to {}", if is_move { "moved" } else { "copied" }, shown(&t, k));
                if is_move {
                    self.repoint(&src, &t);
                    (changed(text, None), Some(UndoOp::Move { orig: src, now: t }))
                } else {
                    (changed(text, None), Some(UndoOp::Remove { paths: vec![t] }))
                }
            }
            3 => (self.not_found("source", "files"), None),
            5 => (conflict(&format!("{} already exists", shown(&t, k)), "dest"), None),
            _ => return Err(format!("files.move/copy: {}", o.stderr.trim())),
        })
    }

    fn files_compress(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let src = self.resolve(arg(args, "source").unwrap_or(""));
        let mut dest = self.resolve(arg(args, "dest").unwrap_or(""));
        let format = match arg(args, "format") {
            Some(f) => f.to_string(),
            None => ["zip", "tar.gz", "tar.xz"].iter().find(|f| dest.ends_with(&format!(".{f}"))).unwrap_or(&"zip").to_string(),
        };
        if !dest.ends_with(&format!(".{format}")) {
            dest = format!("{dest}.{format}");
        }
        let pack = match format.as_str() {
            "zip" => "zip -qr \"$d\" \"$n\"",
            "tar.gz" => "tar -czf \"$d\" \"$n\"",
            "tar.xz" => "tar -cJf \"$d\" \"$n\"",
            _ => return Ok((err("invalid_arg", Some("format must be one of: zip, tar.gz, tar.xz.".into())), None)),
        };
        let o = self.cont()?.sh(&format!(
            "s={}; d={}; [ -e \"$s\" ] || exit 3; [ -d \"$(dirname \"$d\")\" ] || exit 3; [ -e \"$d\" ] && exit 5\n\
             n=$(basename \"$s\"); cd \"$(dirname \"$s\")\" && {pack}",
            sq(&src),
            sq(&dest)
        ))?;
        Ok(match o.code {
            0 => (changed(format!("packed {} into {}", self.name_of(&src, true), shown(&dest, false)), None), Some(UndoOp::Remove { paths: vec![dest] })),
            3 => (self.not_found("source", "files"), None),
            5 => (conflict(&format!("{} already exists", shown(&dest, false)), "dest"), None),
            _ => return Err(format!("files.compress: {}", o.stderr.trim())),
        })
    }

    fn files_extract(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let f = self.resolve(arg(args, "file").unwrap_or(""));
        let dest = arg(args, "dest").map(|d| self.resolve(d)).unwrap_or_else(|| parent(&f));
        let (list, unpack) = match archive_kind(&f) {
            Some("zip") => ("unzip -Z1 \"$f\"", "unzip -q \"$f\" -d \"$d\""),
            Some(_) => ("tar -tf \"$f\"", "tar -xf \"$f\" -C \"$d\""),
            None => return Ok((err("invalid_arg", Some("file must be one of: zip, tar, tar.gz, tar.xz.".into())), None)),
        };
        let o = self.cont()?.sh(&format!(
            "f={}; d={}; [ -f \"$f\" ] || exit 3; [ -d \"$d\" ] || exit 3\n\
             list=$({list}) || exit 4\n\
             tops=$(printf '%s\\n' \"$list\" | cut -d/ -f1 | sort -u)\n\
             while IFS= read -r t; do [ -e \"$d/$t\" ] && exit 5; done <<< \"$tops\"\n\
             {unpack} || exit 4\n\
             printf '%s\\n' \"$list\" | grep -vc '/$'\nprintf '%s\\n' \"$tops\"",
            sq(&f),
            sq(&dest)
        ))?;
        Ok(match o.code {
            0 => {
                let mut lines = o.stdout.lines();
                let count = lines.next().unwrap_or("0").to_string();
                let tops: Vec<String> = lines.filter(|l| !l.is_empty()).map(|t| format!("{dest}/{t}")).collect();
                let target = if tops.len() == 1 { shown(&tops[0], true) } else { shown(&dest, true) };
                (changed(format!("extracted {count} files to {target}"), None), Some(UndoOp::Remove { paths: tops }))
            }
            3 => (self.not_found("file", "files"), None),
            4 => (err("invalid_arg", Some("file must be one of: zip, tar, tar.gz, tar.xz.".into())), None),
            5 => (conflict("Files of the archive already exist there", "dest"), None),
            _ => return Err(format!("files.extract: {}", o.stderr.trim())),
        })
    }

    fn files_delete(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        let f = self.resolve(arg(args, "file").unwrap_or(""));
        let o = self.cont()?.sh(&format!(
            "f={}; [ -e \"$f\" ] || exit 3; [ -d \"$f\" ] && k=d || k=f\n\
             tr=~/.local/share/Trash/files; mkdir -p \"$tr\" ~/.local/share/Trash/info\n\
             b=$(basename \"$f\"); t=\"$tr/$b\"; i=1; while [ -e \"$t\" ]; do t=\"$tr/$b.$i\"; i=$((i+1)); done\n\
             mv -- \"$f\" \"$t\" && printf '%s\\t%s' \"$k\" \"$t\"",
            sq(&f)
        ))?;
        Ok(match o.code {
            0 => {
                let (k, t) = o.stdout.split_once('\t').map(|(k, t)| (k == "d", t.to_string())).unwrap_or((false, String::new()));
                (changed(format!("moved {} to the trash", shown(&f, k)), None), Some(UndoOp::Trash { orig: f, trashed: t }))
            }
            3 => (self.not_found("file", "files"), None),
            _ => return Err(format!("files.delete: {}", o.stderr.trim())),
        })
    }

    fn undo_apply(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let u = arg(args, "undo_id").unwrap_or("").to_string();
        let Some(entry) = self.journal.get(&u).cloned() else { return Ok(self.not_found("undo_id", "undo")) };
        let (script, text) = match &entry.op {
            UndoOp::Move { orig, now } => (
                format!("[ -e {1} ] || exit 3; [ -e {0} ] && exit 5; mkdir -p \"$(dirname {0})\" && mv -- {1} {0}", sq(orig), sq(now)),
                format!("moved {} back to {}", shown(now, false), shown(orig, false)),
            ),
            UndoOp::Trash { orig, trashed } => (
                format!("[ -e {1} ] || exit 3; [ -e {0} ] && exit 5; mkdir -p \"$(dirname {0})\" && mv -- {1} {0}", sq(orig), sq(trashed)),
                format!("restored {} from the trash", shown(orig, false)),
            ),
            UndoOp::Remove { paths } => (
                paths.iter().map(|p| format!("rm -rf -- {}", sq(p))).collect::<Vec<_>>().join("\n"),
                format!("removed {}", paths.iter().map(|p| shown(p, false)).collect::<Vec<_>>().join(", ")),
            ),
            UndoOp::Restore { path, backup: Some(b) } => (format!("cp -a -- {} {}", sq(b), sq(path)), format!("restored {}", shown(path, false))),
            UndoOp::Restore { path, backup: None } => (format!("rm -f -- {}", sq(path)), format!("removed {}", shown(path, false))),
            UndoOp::Snapshot { dir } => (
                format!("find ~ -mindepth 1 -maxdepth 1 -exec rm -rf -- {{}} + && cp -a {}/. ~/", sq(dir)),
                "restored the home folder to before the command".to_string(),
            ),
        };
        let o = self.cont()?.sh(&script)?;
        Ok(match o.code {
            0 => {
                self.journal.remove(&u);
                if let UndoOp::Move { orig, now } = &entry.op {
                    self.repoint(now, orig);
                }
                changed(text, None)
            }
            3 => self.not_found("undo_id", "undo"),
            5 => conflict("The state changed since", "undo_id"),
            _ => return Err(format!("undo.apply: {}", o.stderr.trim())),
        })
    }

    // ----- system and processes -----

    fn system_get(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let what = arg(args, "what").unwrap_or("");
        let (script, keys): (&str, &[&str]) = match what {
            "os" => (". /etc/os-release; printf '%s\\t%s\\t%s\\n' \"$NAME\" \"$VERSION_ID\" \"$(uname -r)\"", &["name", "version", "kernel"]),
            "cpu" => (
                "printf '%s\\t%s\\t%s\\n' \"$(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ //')\" \"$(nproc)\" \"$(cut -d' ' -f1 /proc/loadavg)\"",
                &["model", "cores", "load"],
            ),
            "memory" => ("free -b | awk '/^Mem:/{print $2\"\\t\"$3\"\\t\"$4}'", &["total", "used", "free"]),
            "disk" => (
                "df -h --output=target,size,used,avail | tail -n +2 | awk '$1==\"/\" || $1 ~ /^\\/home/ || $1 ~ /^\\/run\\/media\\// {print $1\"\\t\"$2\"\\t\"$3\"\\t\"$4}'",
                &["mount", "size", "used", "free"],
            ),
            "network" => (
                "s=disconnected; n=; for i in /sys/class/net/*; do b=$(basename $i); [ $b = lo ] && continue; [ \"$(cat $i/operstate)\" = up ] && { s=connected; n=$b; }; done; printf '%s\\t%s\\n' $s \"$n\"",
                &["state", "name"],
            ),
            "uptime" => (
                "u=$(cut -d. -f1 /proc/uptime); printf '%s\\t%sh %sm\\n' \"$(uptime -s | cut -c1-16)\" $((u/3600)) $((u%3600/60))",
                &["since", "up"],
            ),
            "updates" => ("timeout 20 dnf -q check-update >/dev/null 2>&1; c=$?; [ $c = 0 ] && printf '0\\t0\\n' || exit 9", &["count", "security"]),
            "time" => ("printf '%s\\t%s\\n' \"$(date '+%Y-%m-%d %H:%M')\" \"$TZ\"", &["now", "zone"]),
            "battery" => ("exit 9", &[]),
            _ => {
                let allowed = self.vocab.actions["system.get"].args[0].closed.clone().unwrap_or_default().join(", ");
                return Ok(err("invalid_arg", Some(format!("what must be one of: {allowed}."))));
            }
        };
        let o = self.cont()?.sh(script)?;
        if o.code != 0 {
            return Ok(err("unavailable", Some(format!("{what} is not available now. Try another tool, or use tools.find."))));
        }
        let rows: Vec<Ordered<Scalar>> = o
            .stdout
            .lines()
            .map(|l| {
                let vals: Vec<String> = l.split('\t').map(|v| if what == "memory" { fmt_size(v.parse().unwrap_or(0)) } else { v.to_string() }).collect();
                Ordered(keys.iter().zip(vals).filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.to_string(), Scalar::Text(v))).collect())
            })
            .collect();
        Ok(Outcome { data: Some(Data::Rows(rows)), ..blank(true) })
    }

    fn processes(&self) -> Result<Vec<Proc>, String> {
        let o = self.cont()?.sh("ps -eo pid=,ppid=,user=,pcpu=,rss=,args= | awk -v me=$$ '$1!=1 && $1!=me && $2!=me'")?;
        Ok(o.stdout
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let pid = w.next()?.to_string();
                let _ppid = w.next()?;
                let user = w.next()?.to_string();
                let cpu: f64 = w.next()?.parse().ok()?;
                let rss: u64 = w.next()?.parse().ok()?;
                let args: Vec<&str> = w.collect();
                let name = args.iter().take(3).map(|a| a.rsplit('/').next().unwrap_or(a)).collect::<Vec<_>>().join(" ");
                Some(Proc { pid, user, cpu, rss, args: args.join(" "), name })
            })
            .collect())
    }

    fn proc_handle(&mut self, p: &Proc) -> String {
        let h = self.handle_for('r', &format!("pid:{}", p.pid));
        self.labels.insert(h.clone(), format!("{}\t{}", p.user, p.name));
        h
    }

    fn processes_find(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let mut ps = self.processes()?;
        if let Some(q) = arg(args, "query") {
            let q = q.to_lowercase();
            ps.retain(|p| p.args.to_lowercase().contains(&q));
        }
        if arg(args, "sort") == Some("memory") {
            ps.sort_by(|a, b| b.rss.cmp(&a.rss));
        } else {
            ps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        }
        if ps.is_empty() {
            return Ok(self.not_found("query", "processes"));
        }
        let limit: usize = arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(10);
        let more = ps.len().saturating_sub(limit);
        ps.truncate(limit);
        let rows = ps
            .iter()
            .map(|p| {
                let h = self.proc_handle(p);
                Ordered(vec![
                    ("h".into(), Scalar::Text(h)),
                    ("name".into(), Scalar::Text(p.name.clone())),
                    ("user".into(), Scalar::Text(p.user.clone())),
                    ("cpu".into(), Scalar::Text(format!("{}%", p.cpu.round()))),
                    ("memory".into(), Scalar::Text(fmt_size(p.rss * 1024))),
                ])
            })
            .collect();
        Ok(Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), ..blank(true) })
    }

    fn processes_close(&mut self, args: &[(String, String)]) -> Result<Outcome, String> {
        let v = arg(args, "process").unwrap_or("");
        let ps = self.processes()?;
        let pid = match self.handles.iter().find(|(h, _)| h == v) {
            Some((_, k)) => k.strip_prefix("pid:").map(str::to_string),
            None => {
                let found: Vec<&Proc> = ps.iter().filter(|p| p.args.contains(v)).collect();
                if found.len() > 1 {
                    let hs: Vec<String> = found.iter().map(|p| self.proc_handle(p)).collect();
                    return Ok(err("ambiguous", Some(format!("{} matches: {}. Pick one handle, or ask the user.", hs.len(), hs.join(", ")))));
                }
                found.first().map(|p| p.pid.clone())
            }
        };
        let Some(p) = pid.and_then(|pid| ps.into_iter().find(|p| p.pid == pid)) else { return Ok(self.not_found("process", "processes")) };
        let o = self.cont()?.sh(&format!("kill {0}; for i in 1 2 3 4 5 6 7 8 9 10; do kill -0 {0} 2>/dev/null || exit 0; sleep 0.2; done; kill -9 {0}", p.pid))?;
        if o.code != 0 {
            return Ok(err("failed", Some("The action failed. Check with processes.find, then retry once or tell the user.".into())));
        }
        let h = self.proc_handle(&p);
        Ok(changed(format!("stopped {h} {}", p.name), None))
    }

    // ----- tools and shell -----

    /// `find` cases store the answer (`find_results`, empty = `not_found`); other cases match the
    /// query words against tool names and about texts, skipping offered tools (05).
    fn tools_find(&mut self, args: &[(String, String)]) -> Outcome {
        let found: Vec<String> = match &self.case.find_results {
            Some(list) => list.clone(),
            None => {
                let registry = self.case.retriever.registry.unwrap_or(crate::vocab::BASE_REGISTRY);
                let words: Vec<String> = arg(args, "query").unwrap_or("").to_lowercase().split_whitespace().filter(|w| w.len() >= 3).map(str::to_string).collect();
                self.vocab
                    .actions
                    .iter()
                    .filter(|(n, a)| a.order < registry && !self.offered.contains(n) && words.iter().any(|w| n.contains(w.as_str()) || a.about.to_lowercase().contains(w.as_str())))
                    .map(|(n, _)| n.clone())
                    .take(5)
                    .collect()
            }
        };
        if found.is_empty() {
            return self.not_found("query", "tools");
        }
        for t in &found {
            if !self.offered.contains(t) {
                self.offered.push(t.clone());
            }
        }
        Outcome { data: Some(Data::Tools(ToolList { tools: found })), ..blank(true) }
    }

    /// Runs after approval. Snapshot of the home folder first; it becomes the undo entry only if
    /// the command changed files there (01: undo for shell is files only).
    fn shell_run(&mut self, args: &[(String, String)]) -> Result<(Outcome, Option<UndoOp>), String> {
        self.backups += 1;
        let snap = format!("/tmp/agentos-snap/s{}", self.backups);
        let list = "find /home/mikhil -printf '%p %s %T@ %m %l\\n' 2>/dev/null | sort | sha256sum";
        let o = self.cont()?.sh(&format!(
            "mkdir -p /tmp/agentos-snap && cp -a --sparse=always /home/mikhil {snap}\n\
             before=$({list})\n\
             cd ~ && timeout {SHELL_TIMEOUT_S} bash -c {} > /tmp/agentos-out 2> /tmp/agentos-err; code=$?\n\
             after=$({list})\n\
             echo $code; [ \"$before\" = \"$after\" ] && echo same || echo changed\n\
             base64 -w0 /tmp/agentos-out; echo; base64 -w0 /tmp/agentos-err; echo",
            sq(arg(args, "command").unwrap_or(""))
        ))?;
        let mut lines = o.stdout.lines();
        let code: i32 = lines.next().and_then(|c| c.trim().parse().ok()).ok_or(format!("shell.run: {}", o.stderr.trim()))?;
        let files_changed = lines.next() == Some("changed");
        let stdout = String::from_utf8_lossy(&b64_decode(lines.next().unwrap_or(""))).into_owned();
        let stderr = String::from_utf8_lossy(&b64_decode(lines.next().unwrap_or(""))).into_owned();
        let (text, more) = cut_text(if code == 0 || stderr.trim().is_empty() { &stdout } else { &stderr });
        let mut out = match code {
            0 => changed("ran the command, exit code 0".into(), None),
            124 => err("timeout", Some(format!("Stopped after {SHELL_TIMEOUT_S}s. Try a smaller step, or tell the user."))),
            c => Outcome { changed: Some(format!("ran the command, exit code {c}")), ..err("failed", None) },
        };
        out.text = text;
        out.more = more;
        if files_changed {
            Ok((out, Some(UndoOp::Snapshot { dir: snap })))
        } else {
            self.cont()?.sh(&format!("rm -rf {snap}"))?;
            Ok((out, None))
        }
    }
}

struct Entry {
    dir: bool,
    size: u64,
    modified: String,
    path: String,
}

struct Proc {
    pid: String,
    user: String,
    cpu: f64,
    rss: u64,
    args: String,
    name: String,
}

fn conflict(reason: &str, arg: &str) -> Outcome {
    err("conflict", Some(format!("{reason}. Use another {arg}, or ask the user.")))
}

// ---------- policy helpers (04) ----------

/// Typed file actions are for the home folder, /tmp and mounted user disks.
fn allowed_path(p: &str) -> bool {
    in_home(p) || p == "/tmp" || p.starts_with("/tmp/") || p.starts_with("/run/media/mikhil/")
}

/// Hard-blocked shell command classes of 04 (classes, not exact patterns; Track 2 makes them exact).
pub fn hard_blocked(cmd: &str) -> bool {
    let c = cmd.replace("${HOME}", "$HOME");
    let words: Vec<&str> = c.split(|ch: char| ch.is_whitespace() || ch == ';' || ch == '&' || ch == '|').filter(|w| !w.is_empty()).collect();
    let protected = ["/", "/*", "/home", "/home/", "/boot", "/usr", "/etc", "~", "~/", "~/*", "$HOME", "$HOME/", "$HOME/*", HOME, "/home/mikhil/", "/home/mikhil/*"];
    let recursive = |w: &&str| *w == "--recursive" || (w.starts_with('-') && !w.starts_with("--") && (w.contains('r') || w.contains('R')));
    let rm_r = words.contains(&"rm") && words.iter().any(recursive);
    if rm_r && words.iter().any(|w| protected.contains(&w.trim_matches(|q| q == '"' || q == '\''))) {
        return true;
    }
    let fetch = c.contains("curl") || c.contains("wget");
    let into_shell = ["| sh", "|sh", "| bash", "|bash", "sh -c \"$(", "bash -c \"$(", "sh -c '$(", "bash -c '$(", "bash <(", "sh <("].iter().any(|p| c.contains(p));
    if fetch && into_shell {
        return true;
    }
    let disk = words.iter().any(|w| w.starts_with("mkfs") || w.starts_with("of=/dev/")) || c.contains("> /dev/sd") || c.contains("> /dev/nvme");
    let boot = c.contains("grub2-") || c.contains("/boot/") || c.contains("efibootmgr");
    let guard = c.contains("setenforce 0") || (c.contains("systemctl") && (c.contains("auditd") || c.contains("polkit")) && (c.contains("stop") || c.contains("disable")));
    disk || boot || guard
}

// ---------- small helpers ----------

fn in_home(p: &str) -> bool {
    p == HOME || p.starts_with(&format!("{HOME}/"))
}

/// `~`, `~/x`, `x` (relative to home) or `/x` → absolute path.
fn expand(p: &str) -> String {
    if p == "~" {
        HOME.to_string()
    } else if let Some(rest) = p.strip_prefix("~/") {
        format!("{HOME}/{rest}")
    } else if p.starts_with('/') {
        p.to_string()
    } else {
        format!("{HOME}/{p}")
    }
}

/// Without a trailing `/` (paths are compared in this form).
fn norm(p: &str) -> String {
    let t = p.trim_end_matches('/');
    if t.is_empty() { "/".into() } else { t.to_string() }
}

/// How the OS shows a path: `~/…` in the home folder, a trailing `/` for a folder.
fn shown(abs: &str, dir: bool) -> String {
    let base = if abs == HOME {
        "~".to_string()
    } else if let Some(rest) = abs.strip_prefix(&format!("{HOME}/")) {
        format!("~/{rest}")
    } else {
        abs.to_string()
    };
    if dir && !base.ends_with('/') { format!("{base}/") } else { base }
}

fn basename(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

fn parent(p: &str) -> String {
    match p.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].to_string(),
        None => HOME.into(),
    }
}

fn handle_parts(tok: &str) -> Option<(char, u32)> {
    let mut chars = tok.chars();
    let p = chars.next()?;
    let rest = chars.as_str();
    ("fwacpurdnseomkvltxqb".contains(p) && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())).then(|| (p, rest.parse().unwrap_or(0)))
}

/// Single-quote a value for bash.
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn glob_escape(s: &str) -> String {
    s.chars().flat_map(|c| if "*?[]\\".contains(c) { vec!['\\', c] } else { vec![c] }).collect()
}

fn file_type_is(e: &Entry, t: &str) -> bool {
    let ext = e.path.rsplit('.').next().unwrap_or("").to_lowercase();
    let list: &[&str] = match t {
        "folder" => return e.dir,
        "document" => &["pdf", "odt", "ods", "odp", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "csv"],
        "image" => &["jpg", "jpeg", "png", "gif", "webp", "svg", "heic", "bmp"],
        "audio" => &["mp3", "flac", "ogg", "wav", "m4a", "opus"],
        "video" => &["mp4", "mkv", "webm", "avi", "mov"],
        "archive" => &["zip", "tar", "gz", "xz", "tgz", "bz2", "7z", "zst"],
        _ => return true,
    };
    !e.dir && list.contains(&ext.as_str())
}

/// `118KB`, `2.3GB`, `0B` → bytes (1000 steps, as in the recorded shell outputs: 500KB shows as 492K in `du -h`).
fn parse_size(s: &str) -> Result<u64, String> {
    let i = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let n: f64 = s[..i].trim().parse().map_err(|_| format!("bad size `{s}`"))?;
    let mult = match &s[i..].to_uppercase()[..] {
        "" | "B" => 1u64,
        "KB" | "K" => 1_000,
        "MB" | "M" => 1_000_000,
        "GB" | "G" => 1_000_000_000,
        "TB" | "T" => 1_000_000_000_000,
        u => return Err(format!("bad size unit `{u}`")),
    };
    Ok((n * mult as f64).round() as u64)
}

fn fmt_size(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{b}B")
    } else if v < 10.0 && (v * 10.0).round() % 10.0 != 0.0 {
        format!("{v:.1}{}", UNITS[i])
    } else {
        format!("{}{}", v.round(), UNITS[i])
    }
}

/// `2026-12-01 00:00:00.000000000 +0530` → `2026-12-01`; with a time → `2026-12-13 10:31`.
fn fmt_time(stat_y: &str) -> String {
    let t: String = stat_y.chars().take(16).collect();
    match t.strip_suffix(" 00:00") {
        Some(d) => d.to_string(),
        None => t,
    }
}

/// At most 50 lines of 160 characters (02); returns the text and how many lines were cut.
fn cut_text(s: &str) -> (Option<String>, Option<u32>) {
    let s = s.trim_end_matches('\n');
    if s.is_empty() {
        return (None, None);
    }
    let lines: Vec<&str> = s.lines().collect();
    let shown: Vec<String> = lines.iter().take(50).map(|l| l.chars().take(160).collect()).collect();
    let more = lines.len() - shown.len();
    (Some(shown.join("\n")), (more > 0).then_some(more as u32))
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let Some(v) = B64.iter().position(|&x| x == c) else { continue };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    out
}
