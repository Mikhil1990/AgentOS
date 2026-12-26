//! The actions that change files, and their undo (D70). Every change has two halves. `plan` checks
//! everything and changes nothing; its result is what the user is asked about. `apply` runs only
//! after the yes, and only if the same plan still comes out. A change is done completely or not at
//! all: new content is made under a hidden name beside its place and then renamed, never over
//! something that is already there.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use agentos_core::format::fmt_size;

use crate::actions::{Actions, Done, fields, arg, err, not_found, plain, refused, web_address, HINT_ASK_FIRST, HINT_OTHER_KEY, HINT_USER_ONLY};
use crate::aside::version;
use crate::browser::{Act, Aim, Spot, address};
use crate::dates::Fit;
use crate::calendar::Cal;
use crate::mail::Mail;
use crate::clock;
use crate::convert::{Doc, MAX_DOC, picture_names};
use crate::guard::{Refused, holds_private_key};
use crate::vault::Put;

/// Pages of a search that its yes covers (D89).
pub const OPEN_FOUND: usize = 3;
const MAX_EDIT: u64 = 2_000_000;
/// For a file that a web page gets.
const MAX_SEND: u64 = 20_000_000;
const MAX_FIELDS: usize = 300;
/// Stands for the password in the keyring.
const SAVED_PASSWORD: &str = "saved password";
const MAX_APPEND: u64 = 20_000_000;
const MAX_ENTRIES: u64 = 100_000;
const MAX_UNPACKED: u64 = 5_000_000_000;
const MAX_TOOL: Duration = Duration::from_secs(600);
/// Start of the names of unfinished things. Hidden, so the assistant never sees them.
const TEMP: &str = ".agentos-tmp-";

/// What the user is asked, and exactly what a yes allows.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub op: Op,
    pub title: String,
    /// Label and value. Paths are whole and real.
    pub rows: Vec<(String, String)>,
    /// Label and text: what is written.
    pub texts: Vec<(String, String)>,
    /// Everything the change touches, as it was when the user was asked.
    pub seen: Vec<(PathBuf, String)>,
    /// For the history.
    pub target: String,
    /// `changed` of the result.
    pub changed: String,
    /// What the model must tell the user after it, as what an export lost.
    pub note: Option<String>,
}

impl Plan {
    /// Everything the change reads, makes, changes or takes away. No other change may touch it meanwhile.
    pub fn places(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = match &self.op {
            Op::Folder { path } | Op::Write { path, .. } | Op::Trash { path } => vec![path.clone()],
            Op::Move { from, to } | Op::Copy { from, to } | Op::Pack { from, to, .. } => vec![from.clone(), to.clone()],
            Op::Unpack { file, dest, tops, .. } => tops.iter().map(|t| dest.join(t)).chain([file.clone()]).collect(),
            Op::Undo { undo, .. } => match undo {
                Undo::Remove(l) => l.iter().map(|x| x.0.clone()).collect(),
                Undo::Restore { path, .. } => vec![path.clone()],
                Undo::Move { orig, now, .. } => vec![orig.clone(), now.clone()],
                Undo::Trash { orig, trashed, .. } => vec![orig.clone(), trashed.clone()],
                Undo::Draft { .. } | Undo::EventNew { .. } | Undo::EventGone { .. } => vec![],
            },
            Op::Web(_) | Op::Mail(_) | Op::Cal(_) => vec![],
        };
        v.extend(self.seen.iter().map(|s| s.0.clone()));
        v.sort();
        v.dedup();
        v
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Folder { path: PathBuf },
    /// The whole new content. `old` = there is a file now.
    Write { path: PathBuf, data: Vec<u8>, old: bool },
    Move { from: PathBuf, to: PathBuf },
    Copy { from: PathBuf, to: PathBuf },
    Pack { from: PathBuf, to: PathBuf, format: String },
    Unpack { file: PathBuf, dest: PathBuf, kind: Kind, tops: Vec<String> },
    Trash { path: PathBuf },
    Undo { change: i64, undo: Undo },
    /// In the browser (`Actions::web`). It touches no file and has no undo.
    Web(Web),
    Mail(Mail),
    Cal(Cal),
}

impl Op {
    /// Types the saved password into a page: asked about each time, also after "Allow all" (D98).
    pub fn gives_password(&self) -> bool {
        matches!(self, Op::Web(Web::Fill { fields, .. }) if fields.iter().any(|(_, a)| matches!(a, Act::Password)))
    }

    /// The boxes that it ticks and that declare or allow something in the name of the user (D104).
    pub fn declares(&self) -> Vec<String> {
        match self {
            Op::Web(Web::Fill { confirms, .. } | Web::Act { confirms, .. }) => confirms.clone(),
            _ => Vec::new(),
        }
    }

    /// The secret values of the vault that it types, each with the site (D104).
    pub fn secrets(&self) -> Vec<(String, String)> {
        let of = |(s, a): (&Spot, &Act)| match a {
            Act::Secret { key } => Some((address(&s.url).ok()?.host, key.clone())),
            _ => None,
        };
        match self {
            Op::Web(Web::Fill { fields, .. }) => fields.iter().filter_map(|(s, a)| of((s, a))).collect(),
            Op::Web(Web::Act { spot, act, .. }) => of((spot, act)).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// Can it send a form?
    pub fn presses(&self) -> bool {
        matches!(self, Op::Web(Web::Act { spot, act, .. }) if matches!(act, Act::Type { submit: true, .. }) || matches!(act, Act::Click) && ["button", "submit"].contains(&spot.role.as_str()))
    }

    /// The button that sends a form for good, or Enter in a field that is no search. The user says yes to it each time,
    /// also after "Allow all" (D105).
    pub fn sends(&self) -> bool {
        let search = |l: &str| ["search", "find", "such", "recherche", "query"].iter().any(|w| l.to_lowercase().contains(w));
        match self {
            Op::Web(Web::Act { spot, act: Act::Type { submit: true, .. }, .. }) => !search(&spot.label),
            Op::Web(Web::Act { spot, act: Act::Click, .. }) => self.presses() && (crate::vault::sends(&spot.label) || crate::vault::makes_account(&spot.label)),
            _ => false,
        }
    }

    /// How the undo of the draft or event begins that is gone after this (see `Undo::to_text`).
    pub fn ends(&self) -> Option<String> {
        let line = |v: &[&str]| v.iter().map(|s| escape(s) + "\n").collect::<String>();
        match self {
            Op::Mail(Mail::Send { id, .. }) => Some(line(&["draft", id])),
            Op::Cal(Cal::Delete { calendar, id, .. }) => Some(line(&["event-new", calendar, id])),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Zip,
    Tar,
    TarGz,
    TarXz,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Web {
    Open { url: String },
    /// In the user's own browser.
    Own { url: String },
    Find { words: String, limit: usize },
    /// `confirms`: what it declares or allows in the name of the user.
    Act { spot: Spot, act: Act, confirms: Vec<String> },
    /// Several fields of one page, with one question.
    Fill { fields: Vec<(Spot, Act)>, confirms: Vec<String> },
    Close { target: String },
}

/// What an undo does. The stamps are of the state right after the change.
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    /// New things: they go to the trash.
    Remove(Vec<(PathBuf, String)>),
    /// A changed file: the old content comes back from `backup`.
    Restore { path: PathBuf, stamp: String, backup: PathBuf },
    Move { orig: PathBuf, now: PathBuf, stamp: String },
    Trash { orig: PathBuf, trashed: PathBuf, stamp: String },
    /// A new draft goes to the trash of the mail account.
    Draft { id: String, digest: String, subject: String },
    /// A new event is deleted.
    EventNew { calendar: String, id: String, digest: String, title: String },
    /// A deleted event comes back.
    EventGone { calendar: String, contents: String, title: String },
}

impl Undo {
    /// Kind, then the fields, one a line; `\` and line breaks are escaped.
    pub fn to_text(&self) -> String {
        let p = |p: &Path| p.to_string_lossy().into_owned();
        let parts = match self {
            Undo::Remove(v) => std::iter::once("remove".to_string()).chain(v.iter().flat_map(|(a, s)| [p(a), s.clone()])).collect(),
            Undo::Restore { path, stamp, backup } => vec!["restore".into(), p(path), stamp.clone(), p(backup)],
            Undo::Move { orig, now, stamp } => vec!["move".into(), p(orig), p(now), stamp.clone()],
            Undo::Trash { orig, trashed, stamp } => vec!["trash".into(), p(orig), p(trashed), stamp.clone()],
            Undo::Draft { id, digest, subject } => vec!["draft".into(), id.clone(), digest.clone(), subject.clone()],
            Undo::EventNew { calendar, id, digest, title } => vec!["event-new".into(), calendar.clone(), id.clone(), digest.clone(), title.clone()],
            Undo::EventGone { calendar, contents, title } => vec!["event-gone".into(), calendar.clone(), contents.clone(), title.clone()],
        };
        parts.iter().map(|s| escape(s)).collect::<Vec<_>>().join("\n")
    }

    pub fn from_text(t: &str) -> Option<Undo> {
        let v: Vec<String> = t.lines().map(unescape).collect();
        let s = |i: usize| v.get(i).cloned();
        let p = |i: usize| s(i).map(PathBuf::from);
        match v.first()?.as_str() {
            "remove" if v.len() >= 3 && v.len() % 2 == 1 => Some(Undo::Remove(v[1..].chunks(2).map(|c| (PathBuf::from(&c[0]), c[1].clone())).collect())),
            "restore" => Some(Undo::Restore { path: p(1)?, stamp: s(2)?, backup: p(3)? }),
            "move" => Some(Undo::Move { orig: p(1)?, now: p(2)?, stamp: s(3)? }),
            "draft" => Some(Undo::Draft { id: s(1)?, digest: s(2)?, subject: s(3)? }),
            "event-new" => Some(Undo::EventNew { calendar: s(1)?, id: s(2)?, digest: s(3)?, title: s(4)? }),
            "event-gone" => Some(Undo::EventGone { calendar: s(1)?, contents: s(2)?, title: s(3)? }),
            "trash" => Some(Undo::Trash { orig: p(1)?, trashed: p(2)?, stamp: s(3)? }),
            _ => None,
        }
    }

    /// Is everything still as the change left it? A quick look for the list of last actions: the
    /// text of a file is not read. The undo itself checks fully (`plan_undo`).
    pub fn holds(&self) -> bool {
        let same = |p: &Path, s: &str| match fs::symlink_metadata(p) {
            Ok(m) if m.is_file() => s.starts_with(&format!("f:{}:{}.{}:", m.len(), m.mtime(), m.mtime_nsec())),
            Ok(_) => stamp(p).is_ok_and(|(now, _)| now == s),
            Err(_) => false,
        };
        match self {
            Undo::Remove(v) => v.iter().all(|(p, s)| same(p, s)),
            Undo::Restore { path, stamp, .. } => same(path, stamp),
            Undo::Move { orig, now, stamp } => !there(orig) && same(now, stamp),
            Undo::Trash { orig, trashed, stamp } => !there(orig) && same(trashed, stamp),
            // Only the server knows; asking it for each request would take too long.
            Undo::Draft { .. } | Undo::EventNew { .. } | Undo::EventGone { .. } => true,
        }
    }
}

pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")
}

pub fn unescape(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => {}
            },
            (c, _) => out.push(c),
        }
    }
    out
}

/// Characters that a person cannot see, or that change the order of the others, as `\u{202e}`.
pub fn visible(s: &str, text: bool) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let odd = c.is_control()
            || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202f}' | '\u{205f}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
            || (c.is_whitespace() && c != ' ');
        if odd && !(text && (c == '\n' || c == '\t')) { out.extend(c.escape_unicode()) } else { out.push(c) }
    }
    out
}

/// A whole path for the question. Spaces at the edge of a name are shown too.
pub fn full(p: &Path) -> String {
    let parts: Vec<String> = p
        .to_string_lossy()
        .split('/')
        .map(|n| {
            let v = visible(n, false);
            let core = v.trim_matches(' ');
            let lead = v.len() - v.trim_start_matches(' ').len();
            let tail = if core.is_empty() { 0 } else { v.len() - v.trim_end_matches(' ').len() };
            format!("{}{core}{}", "␠".repeat(lead), "␠".repeat(tail))
        })
        .collect();
    parts.join("/")
}

struct Fnv(u64);
impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn add(&mut self, b: &[u8]) {
        for x in b {
            self.0 = (self.0 ^ *x as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// What is inside: entries (with itself), hidden ones, bytes.
#[derive(Default)]
pub struct Tree {
    entries: u64,
    hidden: u64,
    pub bytes: u64,
}

/// Says whether a file or folder is still the same: content and time of a file; names, sizes and
/// times of everything in a folder. Links are not followed.
fn stamp(p: &Path) -> Result<(String, Tree), String> {
    let say = |e: std::io::Error| format!("{}: {e}", p.display());
    let m = fs::symlink_metadata(p).map_err(say)?;
    let mut t = Tree { entries: 1, hidden: 0, bytes: m.len() };
    let mut h = Fnv::new();
    if m.is_file() {
        let mut f = File::open(p).map_err(say)?;
        let mut buf = vec![0; 1 << 16];
        loop {
            match f.read(&mut buf).map_err(say)? {
                0 => break,
                n => h.add(&buf[..n]),
            }
        }
        return Ok((format!("f:{}:{}.{}:{:x}", m.len(), m.mtime(), m.mtime_nsec(), h.0), t));
    }
    if !m.is_dir() {
        return Err("not a file or a folder".into());
    }
    t.bytes = 0;
    let mut todo = vec![p.to_path_buf()];
    while let Some(d) = todo.pop() {
        let mut names: Vec<_> = fs::read_dir(&d).map_err(say)?.collect::<Result<_, _>>().map_err(say)?;
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let m = e.metadata().map_err(say)?;
            t.entries += 1;
            t.hidden += e.file_name().as_bytes().starts_with(b".") as u64;
            if t.entries > MAX_ENTRIES {
                return Err(format!("the folder has more than {MAX_ENTRIES} entries"));
            }
            h.add(e.path().strip_prefix(p).unwrap_or(&d).as_os_str().as_bytes());
            h.add(&[0]);
            if m.is_dir() {
                h.add(b"d");
                todo.push(e.path());
            } else {
                t.bytes += m.len();
                h.add(format!("{:o}:{}:{}.{}", m.mode() & 0o170000, m.len(), m.mtime(), m.mtime_nsec()).as_bytes());
            }
        }
    }
    Ok((format!("d:{}:{:x}", t.entries, h.0), t))
}

/// `3 files or folders inside (1 hidden), 2.1MB`
fn about(t: &Tree, dir: bool) -> String {
    let hidden = if t.hidden > 0 { format!(" ({} of them hidden)", t.hidden) } else { String::new() };
    if dir { format!("folder, {} things inside{hidden}, {}", t.entries - 1, fmt_size(t.bytes)) } else { format!("file, {}", fmt_size(t.bytes)) }
}

pub fn there(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

pub fn is_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Moves; fails when something is at the new place already.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (f, t) = (c(from)?, c(to)?);
    // SAFETY: both are valid C strings for the time of the call.
    match unsafe { libc::renameat2(libc::AT_FDCWD, f.as_ptr(), libc::AT_FDCWD, t.as_ptr(), libc::RENAME_NOREPLACE) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// A place for unfinished work; whatever is left of it goes when this is dropped.
pub struct Temp(pub PathBuf);
impl Temp {
    pub fn new(folder: &Path) -> Temp {
        static N: AtomicU32 = AtomicU32::new(0);
        let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Temp(folder.join(format!("{TEMP}{}-{t:x}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if is_dir(&self.0) {
            let _ = fs::remove_dir_all(&self.0);
        } else {
            let _ = fs::remove_file(&self.0);
        }
    }
}

type R<T> = Result<T, String>;

fn io(what: &str) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{what}: {}", reason(&e))
}

/// The reason in plain words, without the error number.
pub fn reason(e: &std::io::Error) -> String {
    let s = e.to_string();
    s.split(" (os error").next().unwrap_or(&s).to_string()
}

fn sync_folder(p: &Path) {
    if let Some(f) = p.parent().and_then(|d| File::open(d).ok()) {
        let _ = f.sync_all();
    }
}

pub fn new_file(p: &Path, mode: u32) -> R<File> {
    OpenOptions::new().write(true).create_new(true).mode(mode).open(p).map_err(io("could not create the file"))
}

/// Copies one file with its rights and time.
fn copy_file(from: &Path, to: &Path) -> R<()> {
    let say = io("could not copy");
    let m = fs::symlink_metadata(from).map_err(&say)?;
    let mut src = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(from).map_err(&say)?;
    let mut dst = new_file(to, 0o600)?;
    std::io::copy(&mut src, &mut dst).map_err(&say)?;
    dst.set_permissions(fs::Permissions::from_mode(m.mode() & 0o777)).map_err(&say)?;
    dst.set_modified(m.modified().map_err(&say)?).map_err(&say)?;
    dst.sync_all().map_err(&say)
}

fn copy_tree(from: &Path, to: &Path) -> R<()> {
    let say = io("could not copy");
    let m = fs::symlink_metadata(from).map_err(&say)?;
    if m.is_file() {
        return copy_file(from, to);
    }
    if m.is_symlink() {
        return symlink(fs::read_link(from).map_err(&say)?, to).map_err(&say);
    }
    if !m.is_dir() {
        return Err(format!("{} is not a normal file", full(from)));
    }
    fs::create_dir(to).map_err(&say)?;
    for e in fs::read_dir(from).map_err(&say)? {
        let e = e.map_err(&say)?;
        copy_tree(&e.path(), &to.join(e.file_name()))?;
    }
    fs::set_permissions(to, fs::Permissions::from_mode(m.mode() & 0o777 | 0o700)).map_err(&say)
}

/// Runs an installed program with a clean environment. Output goes to `out`, else it is returned.
pub fn tool(name: &str, args: &[&str], folder: &Path, input: Option<File>, out: Option<File>) -> R<(i32, String)> {
    let log = std::env::temp_dir();
    let (o, e) = (Temp::new(&log), Temp::new(&log));
    let keep = out.is_none();
    let stdout = match out {
        Some(f) => f,
        None => new_file(&o.0, 0o600)?,
    };
    let mut child = Command::new(Path::new("/usr/bin").join(name))
        .args(args)
        .current_dir(folder)
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LC_ALL", "C.UTF-8")
        .stdin(input.map_or_else(Stdio::null, Stdio::from))
        .stdout(stdout)
        .stderr(new_file(&e.0, 0o600)?)
        .spawn()
        .map_err(io(name))?;
    let start = Instant::now();
    let code = loop {
        match child.try_wait().map_err(io(name))? {
            Some(s) => break s.code().unwrap_or(-1),
            None if start.elapsed() > MAX_TOOL => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name} took longer than {} minutes", MAX_TOOL.as_secs() / 60));
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let read = |t: &Temp| fs::read(&t.0).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    Ok((code, if keep && code == 0 || name == "unzip" && keep { read(&o) } else { read(&e) }))
}

fn archive_kind(p: &Path) -> Option<Kind> {
    let mut b = Vec::new();
    File::open(p).ok()?.take(512).read_to_end(&mut b).ok()?;
    match b.as_slice() {
        [b'P', b'K', 3 | 5, 4 | 6, ..] => Some(Kind::Zip),
        [0x1f, 0x8b, ..] => Some(Kind::TarGz),
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Some(Kind::TarXz),
        b if b.get(257..262) == Some(b"ustar") => Some(Kind::Tar),
        _ => None,
    }
}

fn tar_flags(k: Kind, mode: &'static str) -> Vec<&'static str> {
    let mut v = vec![mode];
    match k {
        Kind::TarGz => v.push("-z"),
        Kind::TarXz => v.push("-J"),
        _ => {}
    }
    v.extend(["-f", "-"]);
    v
}

/// The files, bytes and top names of an archive, from its own list.
fn archive_list(f: &Path, k: Kind) -> Result<(u64, u64, Vec<String>), String> {
    let input = File::open(f).map_err(io("could not open the archive"))?;
    // Fields before the name, and which one is the size.
    let ((code, text), skip, at) = match k {
        Kind::Zip => (tool("unzip", &["-Z", "-s", "-h-t", "/proc/self/fd/0"], Path::new("/"), Some(input), None)?, 8, 3),
        _ => {
            let mut a = tar_flags(k, "-t");
            a.extend(["-v", "--full-time", "--quoting-style=escape"]);
            (tool("tar", &a, Path::new("/"), Some(input), None)?, 5, 2)
        }
    };
    if code != 0 {
        return Err("it cannot be read as an archive".into());
    }
    let (mut files, mut bytes, mut tops) = (0, 0u64, Vec::<String>::new());
    // The list of a zip starts with two lines about the archive.
    for l in text.lines().skip(if k == Kind::Zip { 2 } else { 0 }) {
        let mut rest = l;
        let mut size = 0;
        for i in 0..skip {
            rest = rest.trim_start();
            let end = rest.find(' ').ok_or("its list cannot be read")?;
            if i == at {
                size = rest[..end].parse().map_err(|_| "its list cannot be read")?;
            }
            rest = &rest[end..];
        }
        // One space before the name; more belong to it.
        let name = rest.strip_prefix(' ').unwrap_or(rest);
        match l.as_bytes()[0] {
            b'-' => files += 1,
            // Some programs write no file type into a zip. `check_unpacked` looks at the real files too.
            b'?' if k == Kind::Zip => files += 1,
            b'd' => {}
            _ => return Err("it holds links or special files, which are not unpacked".into()),
        }
        if name.starts_with('/') || name.split('/').any(|c| c == "..") {
            return Err("it holds a path that leads out of the folder".into());
        }
        bytes = bytes.saturating_add(size);
        let Some(top) = name.split('/').find(|c| !c.is_empty() && *c != ".") else { continue };
        if !tops.iter().any(|t| t == top) {
            tops.push(top.to_string());
        }
        if files > MAX_ENTRIES || bytes > MAX_UNPACKED || tops.len() > 1000 {
            return Err(format!("it is too large (limit {} files and {})", MAX_ENTRIES, fmt_size(MAX_UNPACKED)));
        }
    }
    if tops.is_empty() {
        return Err("it is empty".into());
    }
    Ok((files, bytes, tops))
}

/// The folder where the desktop keeps deleted files.
pub fn trash_folder() -> PathBuf {
    let data = std::env::var("XDG_DATA_HOME").ok().map(PathBuf::from).filter(|p| p.is_absolute());
    data.unwrap_or_else(|| crate::config::home().join(".local/share")).join("Trash")
}

/// To the desktop's trash, so the Files app can restore it too (FreeDesktop trash rules).
fn to_trash(p: &Path, trash: &Path, date: &str) -> R<PathBuf> {
    let say = io("could not use the trash");
    for d in ["files", "info"] {
        fs::create_dir_all(trash.join(d)).map_err(&say)?;
    }
    let name = p.file_name().and_then(|n| n.to_str()).ok_or("the name cannot be read")?;
    let code: String = p.as_os_str().as_bytes().iter().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(b) { (*b as char).to_string() } else { format!("%{b:02X}") }).collect();
    for i in 1..10_000 {
        let n = if i == 1 { name.to_string() } else { format!("{name}.{i}") };
        let info = trash.join("info").join(format!("{n}.trashinfo"));
        let mut f = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(say(e)),
        };
        let to = trash.join("files").join(&n);
        let r = write!(f, "[Trash Info]\nPath={code}\nDeletionDate={date}\n").and_then(|_| f.sync_all()).and_then(|_| rename_new(p, &to));
        match r {
            Ok(()) => return Ok(to),
            Err(e) => {
                let _ = fs::remove_file(&info);
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(say(e));
                }
            }
        }
    }
    Err("the trash has too many files of this name".into())
}

fn trash_info(trashed: &Path) -> Option<PathBuf> {
    let name = trashed.file_name()?.to_str()?;
    Some(trashed.parent()?.parent()?.join("info").join(format!("{name}.trashinfo")))
}

fn conflict(what: &str, arg: &str) -> Done {
    plain(err("conflict", Some(&format!("{what}. Use another {arg}, or ask the user."))))
}

pub fn bad(hint: &str) -> Done {
    plain(err("invalid_arg", Some(hint)))
}

pub fn failed(why: &str) -> Done {
    plain(err("failed", Some(&format!("The action failed, and nothing was changed: {why}. Tell the user."))))
}

/// Does this tick something that declares or allows, by its label or by the question of its group? In a
/// group a "No" is an answer in the user's name too.
fn confirmed(s: &Spot, aim: &Aim, a: &Act) -> Option<String> {
    let ticks = s.role == "checkbox" && matches!(a, Act::Click | Act::Check { on: true });
    let group = aim.group.as_deref().filter(|g| crate::vault::declares(g));
    (ticks && (group.is_some() || crate::vault::declares(&s.label))).then(|| group.map_or(s.label.clone(), |g| format!("{g}: {}", s.label)))
}

/// The text as the field wants it: only a date is written in another way.
fn in_form(text: &str, aim: &Aim) -> Result<String, Done> {
    match crate::dates::fit(text, aim.format.as_deref().unwrap_or("")) {
        Fit::Written(t) => Ok(t),
        Fit::No => Ok(text.to_string()),
        Fit::Unclear => Err(bad("It is not clear which number is the day and which the month. Write each date as YYYY-MM-DD; it is put into the form that the field wants.")),
    }
}

pub fn row(k: &str, v: impl Into<String>) -> (String, String) {
    (k.to_string(), v.into())
}

impl Actions {
    /// The real place a changing action names. It must lie in a folder where changes are allowed.
    pub fn place(&self, v: &str, what: &str) -> Result<PathBuf, Done> {
        self.put(&self.resolve(v), true, what)
    }

    /// The real place of something that is only read.
    fn source(&self, v: &str, what: &str) -> Result<PathBuf, Done> {
        let p = self.put(&self.resolve(v), false, what)?;
        self.exists(&p, what)?;
        Ok(p)
    }

    fn put(&self, p: &Path, change: bool, what: &str) -> Result<PathBuf, Done> {
        self.guard.place(p, change).map_err(|r| {
            let wish = if matches!(r, Refused::Outside | Refused::NoChange) { self.guard.wish(p, change) } else { None };
            Done { wish, ..self.no(r, what) }
        })
    }

    fn no(&self, r: Refused, what: &str) -> Done {
        match r {
            Refused::NoChange => {
                let f: Vec<String> = self.guard.change_roots().iter().map(|r| self.shown(r, true)).collect();
                let hint = if f.is_empty() { "Files cannot be changed there. Tell the user.".to_string() } else { format!("Files can be changed only inside {}. Tell the user.", f.join(" and ")) };
                Done { policy: "blocked: changes are not allowed there", ..plain(err("blocked", Some(&hint))) }
            }
            r => refused(r, what),
        }
    }

    fn exists(&self, p: &Path, what: &str) -> Result<(), Done> {
        match fs::symlink_metadata(p) {
            Err(_) => Err(not_found(what, "files")),
            Ok(m) if m.is_symlink() => Err(bad(&format!("{what} is a link to another place. Links are not changed. Tell the user."))),
            Ok(m) if m.is_dir() || m.is_file() => Ok(()),
            Ok(_) => Err(not_found(what, "files")),
        }
    }

    /// Something that is changed itself: it exists, and it is not one of the allowed folders.
    pub fn existing(&self, v: &str, what: &str) -> Result<PathBuf, Done> {
        let p = self.place(v, what)?;
        self.exists(&p, what)?;
        if self.guard.change_roots().iter().any(|r| r.starts_with(&p)) {
            return Err(Done { policy: "blocked: the allowed folder itself", ..plain(err("blocked", Some("This is the folder that holds the changes. It cannot be changed itself. Tell the user."))) });
        }
        Ok(p)
    }

    /// The parent folder must be there.
    pub fn free(&self, p: &Path, what: &str) -> Result<(), Done> {
        if there(p) { Err(conflict(&format!("{} already exists", self.shown(p, is_dir(p))), what)) } else { Ok(()) }
    }

    pub fn stamped(&self, p: &Path) -> Result<(String, Tree), Done> {
        stamp(p).map_err(|e| failed(&e))
    }

    /// The change a call asks for. `Err` = the answer to the model; the user is not asked.
    pub fn plan(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        let a = |k: &str| arg(args, k).unwrap_or("");
        let plan = |op, title: &str, rows, seen, target: &Path, changed| Plan { op, title: title.into(), rows, texts: vec![], seen, target: self.shown(target, is_dir(target)), changed, note: None };
        match action {
            "web.open" => {
                let own = a("where") == "own_browser";
                let a = web_address(args)?;
                if own {
                    let rows = vec![row("Site", visible(&a.host, false)), row("Address", visible(&a.text, false)), row("Opens in", "Your own browser, where you may be logged in. The assistant cannot see or use it.")];
                    return Ok(Plan { op: Op::Web(Web::Own { url: a.text.clone() }), title: "Open a page in your own browser".into(), rows, texts: vec![], seen: vec![], target: a.text.clone(), changed: format!("opened {} in the user's own browser", a.text), note: None });
                }
                let rows = vec![row("Site", visible(&a.host, false)), row("Address", visible(&a.text, false)), row("Why asked", "Your request does not name this address. The address itself can carry data to the site.")];
                Ok(Plan { op: Op::Web(Web::Open { url: a.text.clone() }), title: "Open a web page".into(), rows, texts: vec![], seen: vec![], target: a.text.clone(), changed: format!("opened {}", a.text), note: None })
            }
            "web.find" => {
                let words = a("query").split_whitespace().collect::<Vec<_>>().join(" ");
                if words.is_empty() || words.chars().count() > 300 {
                    return Err(bad("query must be one of: the words to search for, at most 300 characters."));
                }
                let limit = a("limit").parse().unwrap_or(5).clamp(1, crate::actions::MAX_ROWS);
                let rows = vec![row("Search words", visible(&words, false)), row("Site", visible(&self.search_host(), false)), row("Why asked", "The words leave this computer, and the search site sees them."), row("Then", format!("Up to {OPEN_FOUND} of the pages that this search finds may be opened for this request, without another question."))];
                Ok(Plan { op: Op::Web(Web::Find { words: words.clone(), limit }), title: "Search the web".into(), rows, texts: vec![], seen: vec![], target: format!("“{words}”"), changed: String::new(), note: None })
            }
            "page.click" | "page.type" => self.plan_act(action, args),
            "page.fill" => self.plan_fill(args),
            "tabs.close" => {
                let t = self.tab_now(args)?;
                let rows = vec![row("Page", visible(&t.title, false)), row("Address", visible(&t.url, false)), row("Undo", "Not possible. What was typed in the page is gone.")];
                Ok(Plan { op: Op::Web(Web::Close { target: t.target }), title: "Close a web page".into(), rows, texts: vec![], seen: vec![], target: t.url.clone(), changed: format!("closed {}", a("tab")), note: None })
            }
            "files.create" => {
                let folder = a("type") == "folder" || (arg(args, "type").is_none() && arg(args, "content").is_none() && a("path").ends_with('/'));
                let p = self.place(a("path"), "path")?;
                self.free(&p, "path")?;
                let changed = format!("created {}", self.shown(&p, folder));
                if folder {
                    return Ok(plan(Op::Folder { path: p.clone() }, "Create a folder", vec![row("New folder", full(&p))], vec![], &p, changed));
                }
                let mut r = plan(Op::Write { path: p.clone(), data: a("content").into(), old: false }, "Create a file", vec![row("New file", full(&p))], vec![], &p, changed);
                r.texts.push(row("Its text", a("content")));
                Ok(r)
            }
            "files.write" => {
                let p = self.place(a("file"), "file")?;
                let changed = format!("wrote {}", self.shown(&p, false));
                let append = a("mode") == "append";
                if !there(&p) {
                    let mut r = plan(Op::Write { path: p.clone(), data: a("content").into(), old: false }, "Create a file", vec![row("New file", full(&p))], vec![], &p, changed);
                    r.texts.push(row("Its text", a("content")));
                    return Ok(r);
                }
                let p = self.existing(a("file"), "file")?;
                if is_dir(&p) {
                    return Err(bad("file must be one of: a file, not a folder."));
                }
                let (s, t) = self.stamped(&p)?;
                let mut data = Vec::new();
                if append {
                    if t.bytes > MAX_APPEND {
                        return Err(bad("The file is too large to add text to it. Tell the user."));
                    }
                    data = fs::read(&p).map_err(|e| failed(&reason(&e)))?;
                }
                data.extend_from_slice(a("content").as_bytes());
                let rows = vec![row("File", full(&p)), row("Now", about(&t, false))];
                let mut r = plan(Op::Write { path: p.clone(), data, old: true }, if append { "Add text to the end of a file" } else { "Replace all text of a file" }, rows, vec![(p.clone(), s)], &p, changed);
                r.texts.push(row(if append { "Text to add" } else { "New text" }, a("content")));
                if !append {
                    let old = fs::read(&p).ok().filter(|b| b.len() as u64 <= MAX_EDIT && !b.contains(&0)).and_then(|b| String::from_utf8(b).ok());
                    r.texts.push(row("Text now, which will be gone", old.unwrap_or_else(|| "(not a plain text file, or a long one)".into())));
                }
                Ok(r)
            }
            "files.edit" => {
                let p = self.existing(a("file"), "file")?;
                if is_dir(&p) {
                    return Err(not_found("file", "files"));
                }
                let (s, t) = self.stamped(&p)?;
                let raw = if t.bytes <= MAX_EDIT { fs::read(&p).map_err(|e| failed(&reason(&e)))? } else { vec![0] };
                let text = match String::from_utf8(raw) {
                    Ok(t) if !t.contains('\0') => t,
                    _ => return Err(bad("This is not a plain text file, or it is too long. Tell the user.")),
                };
                if holds_private_key(&text) {
                    return Err(refused(Refused::Secret, "file"));
                }
                let (find, new) = (a("find"), a("replace"));
                let n = if find.is_empty() { 0 } else { text.matches(find).count() };
                match n {
                    0 => return Err(plain(err("not_found", Some("The text in find is not in the file. Read the file with files.read, then use its exact text.")))),
                    1 => {}
                    n => return Err(plain(err("ambiguous", Some(&format!("The text in find is in the file {n} times. Use a longer piece of it that is there once."))))),
                }
                let line = text[..text.find(find).unwrap_or(0)].matches('\n').count() + 1;
                let changed = format!("replaced 1 match in {}", self.shown(&p, false));
                let mut r = plan(Op::Write { path: p.clone(), data: text.replacen(find, new, 1).into(), old: true }, "Change text in a file", vec![row("File", full(&p)), row("Line", line.to_string())], vec![(p.clone(), s)], &p, changed);
                r.texts = vec![row("Old text", find), row("New text", new)];
                Ok(r)
            }
            "files.move" | "files.copy" => {
                let moves = action == "files.move";
                let from = if moves { self.existing(a("source"), "source")? } else { self.source(a("source"), "source")? };
                let name = from.file_name().unwrap_or_default().to_os_string();
                let raw = a("dest");
                let dest = self.resolve(raw);
                let to = if fs::metadata(&dest).is_ok_and(|m| m.is_dir()) {
                    self.place(&dest.join(&name).to_string_lossy(), "dest")?
                } else if raw.ends_with('/') || self.is_handle(raw) {
                    self.place(raw, "dest")?;
                    return Err(plain(err("not_found", Some("The folder in dest does not exist. Create it first with files.create, or ask the user."))));
                } else {
                    self.place(raw, "dest")?
                };
                if to.starts_with(&from) && to != from {
                    return Err(bad("dest is inside source. Use another dest."));
                }
                self.free(&to, "dest")?;
                let (s, t) = self.stamped(&from)?;
                let d = is_dir(&from);
                let same = from.parent() == to.parent();
                let title = match (moves, same, d) {
                    (true, true, true) => "Rename a folder",
                    (true, true, false) => "Rename a file",
                    (true, false, true) => "Move a folder",
                    (true, false, false) => "Move a file",
                    (false, _, true) => "Copy a folder",
                    (false, _, false) => "Copy a file",
                };
                let changed = format!("{} {} to {}", if moves { "moved" } else { "copied" }, self.shown(&from, d), self.shown(&to, d));
                let rows = vec![row("From", full(&from)), row("To", full(&to)), row("What", about(&t, d))];
                let target = format!("{} → {}", self.shown(&from, d), self.shown(&to, d));
                let op = if moves { Op::Move { from: from.clone(), to } } else { Op::Copy { from: from.clone(), to } };
                Ok(Plan { target, ..plan(op, title, rows, vec![(from.clone(), s)], &from, changed) })
            }
            "files.compress" => {
                let from = self.source(a("source"), "source")?;
                let raw = a("dest");
                let format = match arg(args, "format") {
                    Some(f) => f.to_string(),
                    None => ["zip", "tar.gz", "tar.xz"].into_iter().find(|f| raw.ends_with(&format!(".{f}"))).unwrap_or("zip").to_string(),
                };
                let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let mut dest = self.resolve(raw).to_string_lossy().into_owned();
                if fs::metadata(&dest).is_ok_and(|m| m.is_dir()) {
                    dest = format!("{}/{name}.{format}", dest.trim_end_matches('/'));
                } else if !dest.ends_with(&format!(".{format}")) {
                    dest = format!("{dest}.{format}");
                }
                let to = self.place(&dest, "dest")?;
                if to.starts_with(&from) {
                    return Err(bad("dest is inside source. Use another dest."));
                }
                self.free(&to, "dest")?;
                let (s, t) = self.stamped(&from)?;
                let d = is_dir(&from);
                let rows = vec![row("From", full(&from)), row("New archive", full(&to)), row("What", about(&t, d))];
                let changed = format!("packed {} into {}", self.shown(&from, d), self.shown(&to, false));
                Ok(plan(Op::Pack { from: from.clone(), to: to.clone(), format }, "Pack into an archive", rows, vec![(from, s)], &to, changed))
            }
            "files.extract" => {
                let file = self.source(a("file"), "file")?;
                let Some(kind) = archive_kind(&file) else { return Err(bad("file must be one of: zip, tar, tar.gz, tar.xz.")) };
                let to = arg(args, "dest").map(|d| self.resolve(d)).unwrap_or_else(|| file.parent().unwrap_or(Path::new("/")).to_path_buf());
                // `x` stands for the names from the archive.
                let inner = self.place(&to.join("x").to_string_lossy(), "dest")?;
                let dest = inner.parent().unwrap_or(&inner).to_path_buf();
                let (files, bytes, tops) = archive_list(&file, kind).map_err(|e| bad(&format!("The archive was not unpacked: {e}. Tell the user.")))?;
                if let Some(t) = tops.iter().find(|t| there(&dest.join(t))) {
                    return Err(conflict(&format!("{} already exists", self.shown(&dest.join(t), false)), "dest"));
                }
                let (s, _) = self.stamped(&file)?;
                let mut names = tops.iter().take(10).map(|t| visible(t, false)).collect::<Vec<_>>().join("\n");
                if tops.len() > 10 {
                    names += &format!("\nand {} more", tops.len() - 10);
                }
                let rows = vec![row("Archive", full(&file)), row("Into", full(&dest)), row("What", format!("{files} files, {}", fmt_size(bytes))), row("New there", names)];
                let target = if tops.len() == 1 { dest.join(&tops[0]) } else { dest.clone() };
                let changed = format!("extracted {files} files to {}", self.shown(&target, tops.len() > 1 || files > 1));
                Ok(plan(Op::Unpack { file: file.clone(), dest, kind, tops }, "Unpack an archive", rows, vec![(file, s)], &target, changed))
            }
            "files.delete" => {
                let p = self.existing(a("file"), "file")?;
                let (s, t) = self.stamped(&p)?;
                let d = is_dir(&p);
                let rows = vec![row(if d { "Folder" } else { "File" }, full(&p)), row("What", about(&t, d))];
                Ok(plan(Op::Trash { path: p.clone() }, "Move to the trash", rows, vec![(p.clone(), s)], &p, format!("moved {} to the trash", self.shown(&p, d))))
            }
            "docs.create" => {
                match arg(args, "type") {
                    None | Some("document") => {}
                    Some("spreadsheet") => return self.plan_new_sheet(a("path"), a("text")),
                    Some(_) => return Err(bad("Only documents and spreadsheets can be made yet. Tell the user.")),
                }
                // Asked for by its ending.
                if self.new_sheet_kind(a("path")).is_some() {
                    return self.plan_new_sheet(a("path"), a("text"));
                }
                let raw = a("path");
                let mut p = self.place(raw, "path")?;
                match Doc::of(&p) {
                    Some(Doc::Markdown) => {}
                    None if p.extension().is_none() && !is_dir(&p) => p = self.place(&format!("{}.md", self.resolve(raw).display()), "path")?,
                    _ => return Err(bad("New documents are Markdown files. Use a path that ends with .md; after that docs.export can make a pdf, docx or odt file of it.")),
                }
                self.free(&p, "path")?;
                let changed = format!("created {}", self.shown(&p, false));
                let mut r = plan(Op::Write { path: p.clone(), data: a("text").into(), old: false }, "Create a document", vec![row("New file", full(&p))], vec![], &p, changed);
                r.texts.push(row("Its text", a("text")));
                Ok(r)
            }
            "sheets.set" | "docs.edit" | "docs.write" | "docs.set" => self.plan_office(action, args),
            "email.create" | "email.send" => self.plan_email(action, args),
            "calendar.create" | "calendar.delete" => self.plan_calendar(action, args),
            "docs.export" => self.plan_export(a("file"), a("format"), arg(args, "dest")),
            _ => Err(plain(err("unknown_tool", None))),
        }
    }

    /// Makes the new file already now, in memory: the question says what it would lose.
    fn plan_export(&self, file: &str, format: &str, dest: Option<&str>) -> Result<Plan, Done> {
        let Some(office) = &self.office else { return Err(plain(err("unavailable", Some("The converters are not installed. Tell the user.")))) };
        let from = self.source(file, "file")?;
        let doc = if is_dir(&from) { None } else { Doc::of(&from) };
        let Some(doc) = doc else { return Err(bad("This file cannot be exported. It must be one of: md, docx, odt, xlsx, ods, csv, pdf, doc, xls, rtf. Tell the user.")) };
        if !doc.targets().contains(&format) {
            return Err(bad(&format!("format must be one of: {} for this file.", doc.targets().join(", "))));
        }
        let mut to = dest.map_or_else(|| from.with_extension(format), |d| self.resolve(d));
        if dest.is_some_and(|d| d.ends_with('/')) && !is_dir(&to) {
            return Err(plain(err("not_found", Some("The folder in dest does not exist. Create it first with files.create, or ask the user."))));
        }
        if fs::metadata(&to).is_ok_and(|m| m.is_dir()) {
            to = to.join(from.with_extension(format).file_name().unwrap_or_default());
        }
        if to.extension().is_none_or(|e| !e.eq_ignore_ascii_case(format)) {
            to = PathBuf::from(format!("{}.{format}", to.display()));
        }
        let to = self.place(&to.to_string_lossy(), "dest")?;
        self.free(&to, "dest")?;
        let (s, t) = self.stamped(&from)?;
        if t.bytes > MAX_DOC {
            return Err(bad("The file is too large to export. Tell the user."));
        }
        let data = fs::read(&from).map_err(|e| failed(&reason(&e)))?;
        let mut seen = vec![(from.clone(), s)];
        let mut pictures = Vec::new();
        if doc == Doc::Markdown {
            // Each picture must be one that may be read; the others count as lost.
            let mut left = MAX_DOC;
            for name in picture_names(&String::from_utf8_lossy(&data)) {
                let Ok((mut f, p)) = self.guard.open(&from.with_file_name(&name)) else { continue };
                let size = f.metadata().ok().filter(|m| m.is_file()).map_or(u64::MAX, |m| m.len());
                let mut b = Vec::new();
                if size > left || f.read_to_end(&mut b).is_err() {
                    continue;
                }
                left -= size;
                seen.push((p.clone(), self.stamped(&p)?.0));
                pictures.push((name, b));
            }
        }
        let key = seen.iter().map(|(p, s)| format!("{}\n{s}\n", p.display())).collect::<String>() + format;
        let made = office.export(&key, doc, &data, &pictures, format).map_err(|e| failed(&format!("the file could not be exported, because {e}")))?;
        let found = match (made.lost.is_empty(), made.check) {
            (_, "") if made.lost.is_empty() => "Not possible for this kind of file. Compare the new file yourself.".to_string(),
            (true, c) => c.to_string(),
            (false, _) => format!("Missing in the new file: {}.", made.lost.join("; ")),
        };
        let mut rows = vec![row("From", full(&from)), row("New file", full(&to)), row("What", format!("{format} file, {}", fmt_size(made.data.len() as u64))), row("Check", visible(&found, false)), row("Original", "stays as it is")];
        let (a, b) = (self.shown(&from, false), self.shown(&to, false));
        if let Some(w) = made.warn {
            rows.push(row("Take care", w));
        }
        let mut note = match (made.lost.is_empty(), made.check) {
            (true, "") => Some("It could not be checked whether all of the original is in the new file. Tell the user.".to_string()),
            (true, _) => None,
            _ => Some(format!("Tell the user what is missing in the new file: {}. The original is complete.", visible(&made.lost.join("; "), false))),
        };
        if let Some(w) = made.warn {
            note = Some(format!("{}Tell the user: {w}", note.map(|n| n + " ").unwrap_or_default()));
        }
        Ok(Plan { op: Op::Write { path: to.clone(), data: made.data, old: false }, title: "Export a document".into(), rows, texts: vec![], seen, target: format!("{a} → {b}"), changed: format!("exported {a} to {b}"), note })
    }

    /// The undo of an earlier change. `Err` when something is not as the change left it.
    pub fn plan_undo(&self, change: i64, undo: &Undo) -> Result<Plan, Done> {
        let gone = |p: &Path| conflict(&format!("The state changed since: {} is no longer there", self.shown(p, false)), "undo_id");
        let other = |p: &Path| conflict(&format!("The state changed since: {} was changed after that", self.shown(p, false)), "undo_id");
        let taken = |p: &Path| conflict(&format!("The state changed since: something else is now at {}", self.shown(p, false)), "undo_id");
        // The settings may have changed since, and a folder may be a link now.
        let same_place = |p: &Path| match self.guard.place(p, true) {
            Ok(q) if q == p => Ok(()),
            Ok(_) => Err(other(p)),
            Err(Refused::NotFound) => Err(gone(p.parent().unwrap_or(p))),
            Err(_) => self.put(p, true, "undo_id").map(|_| ()),
        };
        let same = |p: &Path, s: &str| match stamp(p) {
            Err(_) if !there(p) => Err(gone(p)),
            Ok((now, _)) if now == s => Ok(()),
            _ => Err(other(p)),
        };
        let (title, rows, seen, target, changed) = match undo {
            Undo::Remove(v) => {
                for (p, s) in v {
                    same_place(p)?;
                    same(p, s)?;
                }
                let names: Vec<String> = v.iter().map(|(p, _)| self.shown(p, is_dir(p))).collect();
                let shown = if names.len() > 3 { format!("{} and {} more", names[..3].join(", "), names.len() - 3) } else { names.join(", ") };
                let rows = v.iter().map(|(p, _)| row("To the trash", full(p))).collect();
                ("Undo: remove what was made", rows, v.clone(), shown.clone(), format!("moved {shown} to the trash"))
            }
            Undo::Restore { path, stamp: s, backup } => {
                same_place(path)?;
                same(path, s)?;
                let Ok((b, t)) = stamp(backup) else { return Err(plain(err("not_found", Some("The saved old version is gone, so this cannot be undone. Tell the user.")))) };
                let rows = vec![row("File", full(path)), row("Gets back", format!("its text from before the change, {}", fmt_size(t.bytes)))];
                ("Undo: bring back the old text", rows, vec![(path.clone(), s.clone()), (backup.clone(), b)], self.shown(path, false), format!("restored {}", self.shown(path, false)))
            }
            Undo::Move { orig, now, stamp: s } => {
                same_place(now)?;
                same_place(orig)?;
                same(now, s)?;
                if there(orig) {
                    return Err(taken(orig));
                }
                let d = is_dir(now);
                let text = format!("moved {} back to {}", self.shown(now, d), self.shown(orig, d));
                ("Undo: move back", vec![row("From", full(now)), row("Back to", full(orig))], vec![(now.clone(), s.clone())], format!("{} → {}", self.shown(now, d), self.shown(orig, d)), text)
            }
            Undo::Trash { orig, trashed, stamp: s } => {
                same_place(orig)?;
                same(trashed, s).map_err(|_| conflict(&format!("The state changed since: {} is no longer in the trash as it was", self.shown(orig, false)), "undo_id"))?;
                if there(orig) {
                    return Err(taken(orig));
                }
                let d = is_dir(trashed);
                ("Undo: take out of the trash", vec![row("Back to", full(orig))], vec![(trashed.clone(), s.clone())], self.shown(orig, d), format!("restored {} from the trash", self.shown(orig, d)))
            }
            Undo::Draft { id, digest, subject } => {
                self.same_draft(id, digest)?;
                ("Undo: remove the draft", vec![row("Draft", visible(subject, false)), row("Goes to", "the trash of your mail account")], vec![], format!("“{subject}”"), format!("moved the draft “{subject}” to the trash"))
            }
            Undo::EventNew { calendar, id, digest, title } => {
                self.same_event(calendar, id, digest)?;
                ("Undo: remove the event", vec![row("Event", visible(title, false))], vec![], title.clone(), format!("removed the event {title}"))
            }
            Undo::EventGone { calendar, contents, title } => {
                if self.event_is_back(calendar, contents) {
                    return Err(plain(err("conflict", Some("The event is in the calendar again already. Tell the user."))));
                }
                ("Undo: bring back the event", vec![row("Event", visible(title, false))], vec![], title.clone(), format!("brought back the event {title}"))
            }
        };
        Ok(Plan { op: Op::Undo { change, undo: undo.clone() }, title: title.into(), rows, texts: vec![], seen, target, changed, note: None })
    }

    /// Does what the user allowed. `Err` = nothing was changed (or it says what was).
    /// `backup` is a free place in our own data folder.
    pub fn apply(&self, plan: &Plan, backup: &Path) -> R<Option<Undo>> {
        let taken = |e: std::io::Error| if e.kind() == std::io::ErrorKind::AlreadyExists { "something appeared at that place".to_string() } else { reason(&e) };
        let mark = |p: &Path| stamp(p).map(|(s, _)| s).unwrap_or_default();
        let folder = |p: &Path| p.parent().unwrap_or(Path::new("/")).to_path_buf();
        let date = self.clock.trash_date(clock::now());
        match &plan.op {
            Op::Folder { path } => {
                fs::create_dir(path).map_err(taken)?;
                sync_folder(path);
                Ok(Some(Undo::Remove(vec![(path.clone(), mark(path))])))
            }
            Op::Write { path, data, old } => {
                let t = Temp::new(&folder(path));
                let mut f = new_file(&t.0, if *old { 0o600 } else { 0o666 })?;
                f.write_all(data).and_then(|_| f.sync_all()).map_err(io("could not write"))?;
                if !old {
                    rename_new(&t.0, path).map_err(taken)?;
                    sync_folder(path);
                    return Ok(Some(Undo::Remove(vec![(path.clone(), mark(path))])));
                }
                let mode = fs::symlink_metadata(path).map_err(io("could not read the file"))?.mode();
                f.set_permissions(fs::Permissions::from_mode(mode & 0o777)).map_err(io("could not write"))?;
                self.put_over(path, &t.0, &plan.seen[0].1, Some(backup))?;
                Ok(Some(Undo::Restore { path: path.clone(), stamp: mark(path), backup: backup.to_path_buf() }))
            }
            Op::Move { from, to } => {
                rename_new(from, to).map_err(taken)?;
                sync_folder(from);
                sync_folder(to);
                self.repoint(from, to);
                Ok(Some(Undo::Move { orig: from.clone(), now: to.clone(), stamp: mark(to) }))
            }
            Op::Copy { from, to } => {
                let t = Temp::new(&folder(to));
                copy_tree(from, &t.0)?;
                rename_new(&t.0, to).map_err(taken)?;
                sync_folder(to);
                Ok(Some(Undo::Remove(vec![(to.clone(), mark(to))])))
            }
            Op::Pack { from, to, format } => {
                let t = Temp::new(&folder(to));
                let out = new_file(&t.0, 0o666)?;
                let name = from.file_name().and_then(|n| n.to_str()).ok_or("the name cannot be read")?;
                let name = format!("./{name}");
                let (code, say) = match format.as_str() {
                    "zip" => tool("zip", &["-q", "-r", "-y", "-", &name], &folder(from), None, Some(out))?,
                    f => {
                        let mut a = tar_flags(if f == "tar.gz" { Kind::TarGz } else { Kind::TarXz }, "-c");
                        a.extend(["--transform=s,^\\./,,S", "--", &name]);
                        tool("tar", &a, &folder(from), None, Some(out))?
                    }
                };
                if code != 0 {
                    return Err(format!("the archive could not be made ({})", visible(say.lines().next().unwrap_or("no reason given"), false)));
                }
                File::open(&t.0).and_then(|f| f.sync_all()).map_err(io("could not write"))?;
                rename_new(&t.0, to).map_err(taken)?;
                sync_folder(to);
                Ok(Some(Undo::Remove(vec![(to.clone(), mark(to))])))
            }
            Op::Unpack { file, dest, kind, .. } => {
                let t = Temp::new(dest);
                fs::create_dir(&t.0).map_err(io("could not create a folder"))?;
                let input = File::open(file).map_err(io("could not open the archive"))?;
                let (code, say) = match kind {
                    Kind::Zip => tool("unzip", &["-q", "-n", "-P", "x", "/proc/self/fd/0"], &t.0, Some(input), None)?,
                    k => {
                        let mut a = tar_flags(*k, "-x");
                        a.extend(["--no-same-owner", "--no-same-permissions", "--keep-old-files"]);
                        tool("tar", &a, &t.0, Some(input), None)?
                    }
                };
                if code != 0 {
                    return Err(format!("the archive could not be unpacked ({})", visible(say.lines().next().unwrap_or("no reason given"), false)));
                }
                check_unpacked(&t.0)?;
                let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
                for e in fs::read_dir(&t.0).map_err(io("could not unpack"))?.flatten() {
                    let to = dest.join(e.file_name());
                    if let Err(e) = rename_new(&e.path(), &to) {
                        // All or nothing.
                        for (now, back) in &done {
                            let _ = rename_new(now, back);
                        }
                        return Err(taken(e));
                    }
                    done.push((to, e.path()));
                }
                sync_folder(&t.0);
                Ok(Some(Undo::Remove(done.into_iter().map(|(p, _)| (p.clone(), mark(&p))).collect())))
            }
            Op::Trash { path } => {
                let trashed = to_trash(path, &self.trash, &date)?;
                sync_folder(path);
                Ok(Some(Undo::Trash { orig: path.clone(), stamp: mark(&trashed), trashed }))
            }
            Op::Web(_) | Op::Mail(_) | Op::Cal(_) => Err("this is not a file".into()),
            Op::Undo { undo, .. } => {
                match undo {
                    Undo::Remove(v) => {
                        for (i, (p, _)) in v.iter().enumerate() {
                            to_trash(p, &self.trash, &date).map_err(|e| if i == 0 { e } else { format!("{e}; {i} of {} are already in the trash", v.len()) })?;
                        }
                    }
                    Undo::Restore { path, stamp, backup } => {
                        let t = Temp::new(&folder(path));
                        copy_file(backup, &t.0)?;
                        self.put_over(path, &t.0, stamp, None)?;
                    }
                    Undo::Move { orig, now, .. } => {
                        rename_new(now, orig).map_err(taken)?;
                        sync_folder(orig);
                        sync_folder(now);
                        self.repoint(now, orig);
                    }
                    Undo::Trash { orig, trashed, .. } => {
                        rename_new(trashed, orig).map_err(taken)?;
                        sync_folder(orig);
                        if let Some(i) = trash_info(trashed) {
                            let _ = fs::remove_file(i);
                        }
                    }
                    Undo::Draft { id, .. } => self.drop_draft(id)?,
                    Undo::EventNew { calendar, id, .. } => self.drop_event(calendar, id)?,
                    Undo::EventGone { calendar, contents, .. } => self.bring_back(calendar, contents)?,
                }
                Ok(None)
            }
        }
    }

    /// The file that a page is to get. The user must be allowed to read it, as with `files.read`.
    fn file_to_send(&self, text: &str, hidden: bool) -> Result<(Act, String), Done> {
        let p = self.source(text.trim(), "text")?;
        let m = fs::metadata(&p).map_err(|e| failed(&e.to_string()))?;
        if !m.is_file() || m.len() == 0 || m.len() > MAX_SEND {
            return Err(bad("This needs the path of one file with at most 20 MB."));
        }
        let shown = format!("the file {} ({})", visible(&p.to_string_lossy(), false), fmt_size(m.len()));
        Ok((Act::Send { stamp: version(&p), file: p, hidden }, shown))
    }

    /// What a value does in a field, and how the question says it.
    fn fill_one(&self, spot: &Spot, aim: &Aim, value: &str) -> Result<(Act, String), Done> {
        self.only_the_user_says(spot, aim, value)?;
        let (value, keys) = match self.from_vault(value)? {
            Put::Secret(key) => return self.secret(spot, aim, &key),
            Put::Text(t) => (t, String::new()),
            // A yes or no comes from the user each time: the box may be a declaration.
            Put::Normal(..) if spot.role == "checkbox" => return Err(bad("A checkbox or one choice takes only yes or no, not a saved value. When it declares or allows something, ask the user.")),
            Put::Normal(t, k) => (t, format!("   (from My data: {})", k.join(", "))),
        };
        let (act, shown) = self.fill_with(spot, aim, &value)?;
        Ok((act, shown + &keys))
    }

    /// Work permit, pay and health: what a model works out by itself does not go there, only what the user
    /// said or saved for this. And a saved yes or no is the answer to its own question only (D106).
    fn only_the_user_says(&self, spot: &Spot, aim: &Aim, value: &str) -> Result<(), Done> {
        let asks = format!("{} {}", aim.group.as_deref().unwrap_or(""), spot.label);
        let keys = crate::vault::keys_in(value);
        // A key that is not there gets its own answer. A secret one asks the user itself, for each site.
        let saved: Vec<_> = keys.iter().filter_map(|k| self.vault.as_ref()?.get(k)).filter(|e| !e.secret).collect();
        if saved.iter().any(|e| !crate::vault::fits(&e.key, &asks, ["yes", "no"].contains(&e.value.trim().to_lowercase().as_str()))) {
            return Err(Done { policy: "not run: a saved value of another question", ..bad(HINT_OTHER_KEY) });
        }
        match crate::vault::personal(&asks) {
            Some(t) if keys.is_empty() && !self.asked.iter().any(|q| crate::vault::personal(q) == Some(t)) => Err(Done { policy: "not run: only the user can say this", ..bad(HINT_ASK_FIRST) }),
            _ => Ok(()),
        }
    }

    fn from_vault(&self, value: &str) -> Result<Put, Done> {
        match &self.vault {
            Some(v) => v.put(value).map_err(|why| bad(&why)),
            None => Ok(Put::Text(value.into())),
        }
    }

    /// A secret value: only into a plain field of a page itself, and only over https, as the saved password.
    fn secret(&self, spot: &Spot, aim: &Aim, key: &str) -> Result<(Act, String), Done> {
        let no = |policy, hint: &str| Err(Done { policy, ..plain(err("blocked", Some(hint))) });
        if ["password", "card"].contains(&spot.role.as_str()) {
            return no("blocked: password or card field", HINT_USER_ONLY);
        }
        if spot.role != "field" || aim.list || aim.drawn || aim.file || aim.hides_file {
            return no("blocked: secret value", "A secret value goes only into a normal text field. Tell the user.");
        }
        if aim.framed || !spot.url.starts_with("https://") {
            return no("blocked: secret value", "A secret value goes only into a page with https, and not into a frame of another site. The user can type it in the browser window. Tell the user.");
        }
        Ok((Act::Secret { key: key.into() }, format!("{}{key}   (secret; not shown here, and not told to the assistant)", crate::vault::WORD)))
    }

    fn fill_with(&self, spot: &Spot, aim: &Aim, value: &str) -> Result<(Act, String), Done> {
        let text = in_form(value, aim)?;
        match spot.role.as_str() {
            // Only these words, never a password itself: what a model writes is recorded.
            "password" if value.trim() == SAVED_PASSWORD && aim.password && !aim.framed && spot.url.starts_with("https://") => Ok((Act::Password, "your saved password (not shown here, and not told to the assistant)".into())),
            "password" | "card" => Err(Done { policy: "blocked: password or card field", ..plain(err("blocked", Some(HINT_USER_ONLY))) }),
            _ if aim.file || aim.hides_file => self.file_to_send(value, !aim.file),
            _ if aim.drawn => Ok((Act::Pick { text: text.clone(), typed: spot.role == "field" }, text)),
            "field" => Ok((Act::Type { text: text.clone(), list: aim.list, submit: false }, text)),
            "checkbox" => match value.trim().to_lowercase().as_str() {
                "yes" => Ok((Act::Check { on: true }, "on".into())),
                "no" => Ok((Act::Check { on: false }, "off".into())),
                _ => Err(bad("The value of a checkbox or of one choice is yes or no.")),
            },
            _ => Err(bad("fields may name only fields, lists, checkboxes and places for a file. Press a button with page.click.")),
        }
    }

    /// Many fields of one page, with one question.
    fn plan_fill(&self, args: &[(String, String)]) -> Result<Plan, Done> {
        let list = fields(args);
        if list.is_empty() || list.len() > MAX_FIELDS {
            return Err(bad("fields must have one line for each field, such as: e5 = Anna. At most 300."));
        }
        let (mut out, mut texts, mut first): (Vec<(Spot, Act)>, _, Option<(Spot, Aim)>) = (Vec::new(), Vec::new(), None);
        let mut confirms = Vec::new();
        for (h, v) in &list {
            let (spot, aim) = self.spot(h)?;
            if out.iter().any(|(s, _)| *s == spot) || first.as_ref().is_some_and(|(s, _)| s.target != spot.target) {
                return Err(bad("Each field may stand there once, and all must be in the same tab."));
            }
            // A later one may open when those before it are filled; that is seen then.
            if aim.disabled && out.is_empty() {
                return Err(self.switched_off(&spot));
            }
            let (act, shown) = self.fill_one(&spot, &aim, v)?;
            confirms.extend(confirmed(&spot, &aim, &act));
            let name = format!("{}{}", visible(if spot.label.is_empty() { "(a field without a name)" } else { &spot.label }, false), if aim.framed { " (in a frame, which can belong to another site)" } else { "" });
            texts.push(row(&name, shown));
            out.push((spot.clone(), act));
            first.get_or_insert((spot, aim));
        }
        let Some((spot, aim)) = first else { return Err(bad("fields is empty.")) };
        let host = address(&spot.url).map(|a| a.host).unwrap_or_default();
        let n = out.len();
        let rows = vec![row("Site", visible(&host, false)), row("Page", visible(&format!("{} ({})", aim.title, spot.url), false)), row("Fields", n.to_string()), row("Undo", "Not possible. The site can see the values and files at once. No button that sends the form is pressed.")];
        Ok(Plan { op: Op::Web(Web::Fill { fields: out, confirms }), title: "Fill in a web page".into(), rows, texts, seen: vec![], target: format!("{n} fields on {host}"), changed: format!("filled {n} fields on {host}"), note: None })
    }

    /// A click or a typed text. Everything the question shows comes from the page as it is now.
    fn plan_act(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        let (spot, aim) = self.spot(arg(args, "element").unwrap_or(""))?;
        let clicks = action == "page.click";
        if aim.disabled {
            return Err(self.switched_off(&spot));
        }
        if clicks && aim.file {
            return Err(bad("This chooses a file to send. Use page.fill, with the path of the file as the value."));
        }
        if !clicks && aim.file {
            return Err(bad("This is a place for a file. Use page.fill, with the path of the file as the value."));
        }
        if !clicks && ["password", "card"].contains(&spot.role.as_str()) {
            return Err(Done { policy: "blocked: password or card field", ..plain(err("blocked", Some(HINT_USER_ONLY))) });
        }
        if !clicks && spot.role != "field" {
            return Err(bad("This is not a field to type in. Call tabs.get with what=elements and match, or use page.click."));
        }
        let host = address(&spot.url).map(|a| a.host).unwrap_or_default();
        let what = format!("{} “{}”", spot.role, spot.label);
        let mut rows = vec![row("Site", visible(&host, false)), row("Page", visible(&format!("{} ({})", aim.title, spot.url), false)), row("Element", visible(&what, false))];
        if !aim.text.is_empty() && aim.text != spot.label {
            rows.push(row("It shows", visible(&aim.text.chars().take(300).collect::<String>(), false)));
        }
        if let Some(l) = &aim.leads_to {
            rows.push(row("Leads to", visible(l, false)));
        }
        if aim.framed {
            rows.push(row("Careful", "It is in a frame, a part of the page that can belong to another site."));
        }
        let submit = arg(args, "submit") == Some("yes");
        if !clicks || spot.role == "checkbox" {
            self.only_the_user_says(&spot, &aim, arg(args, "text").unwrap_or(""))?;
        }
        let given = if clicks { Put::Text(String::new()) } else { self.from_vault(arg(args, "text").unwrap_or(""))? };
        let (text, shown, secret) = match given {
            Put::Secret(_) if submit => return Err(bad("Fill a secret value in with page.fill, then press the button of the form.")),
            Put::Secret(key) => {
                let (act, shown) = self.secret(&spot, &aim, &key)?;
                (String::new(), shown, Some(act))
            }
            Put::Text(t) => {
                let t = if clicks { t } else { in_form(&t, &aim)? };
                (t.clone(), t, None)
            }
            Put::Normal(t, k) => {
                let t = in_form(&t, &aim)?;
                (t.clone(), format!("{t}   (from My data: {})", k.join(", ")), None)
            }
        };
        rows.push(row("Undo", if clicks { "Not possible. A click can send a form, buy or delete something." } else if submit { "Not possible. The text and all else in the form is sent to the site." } else { "Not possible. The site can see the text at once. What stands in the field now is replaced." }));
        let (title, act, texts) = if clicks {
            ("Click in a web page", Act::Click, vec![])
        } else {
            (if submit { "Type into a web page and send it" } else { "Type into a web page" }, match secret { Some(a) => a, None if aim.drawn && !submit => Act::Pick { text, typed: true }, None => Act::Type { text, list: aim.list, submit } }, vec![row("Text to type", shown)])
        };
        let changed = format!("{} {} on {host}", if clicks { "clicked" } else if submit { "typed and sent" } else { "typed into" }, arg(args, "element").unwrap_or("").trim());
        let confirms = confirmed(&spot, &aim, &act).into_iter().collect();
        Ok(Plan { op: Op::Web(Web::Act { spot, act, confirms }), title: title.into(), rows, texts, seen: vec![], target: format!("{what} on {host}"), changed, note: None })
    }

    /// Puts finished content in the place of a file, after a copy of the old one is safe.
    fn put_over(&self, path: &Path, new: &Path, was: &str, backup: Option<&Path>) -> R<()> {
        if let Some(b) = backup {
            copy_file(path, b).map_err(|e| format!("the old version could not be saved: {e}"))?;
            sync_folder(b);
        }
        // The last look: nobody wrote to it since the question.
        if stamp(path)?.0 != was {
            if let Some(b) = backup {
                let _ = fs::remove_file(b);
            }
            return Err("the file was changed meanwhile".into());
        }
        fs::rename(new, path).map_err(io("could not write"))?;
        sync_folder(path);
        Ok(())
    }
}

/// Only normal files and folders may come out of an archive.
fn check_unpacked(p: &Path) -> R<()> {
    let say = io("could not check what was unpacked");
    let mut todo = vec![p.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).map_err(&say)? {
            let e = e.map_err(&say)?;
            let m = e.metadata().map_err(&say)?;
            if m.is_dir() {
                todo.push(e.path());
            } else if !m.is_file() || m.nlink() > 1 {
                return Err("the archive holds links or special files".into());
            }
        }
    }
    Ok(())
}
