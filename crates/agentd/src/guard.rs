//! Which paths the assistant may read and change. The real path is resolved first and then checked, so `..`
//! and symlinks cannot leave the allowed folders. Secrets are refused on reads too (04).
//!
//! The folders of the settings are the start. The user's yes in the question window adds more, and
//! `Remove` in the window takes any away (D90); both stand in a file of their own.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use agentos_core::render::json_str;
use serde::Deserialize;

const O_NONBLOCK: i32 = 0o4000; // opening a named pipe must not hang the service

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not in an allowed folder.
    Outside,
    /// Hidden, or a name that looks like a key or password file.
    Secret,
    NotFound,
    /// It may be read, not changed.
    NoChange,
}

/// A folder that an action needs and that is not allowed yet. Only the user can allow it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    /// Its real path.
    pub folder: PathBuf,
    /// Files in it are to be changed, not only read.
    pub change: bool,
}

/// Real paths, without doubles.
#[derive(Default)]
struct Folders {
    read: Vec<PathBuf>,
    /// Files may be changed here; each lies in a readable one.
    change: Vec<PathBuf>,
    file: Option<PathBuf>,
    kept: Kept,
}

/// What the file holds: what the user added to the settings, and what was taken away.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Kept {
    read: Vec<PathBuf>,
    change: Vec<PathBuf>,
    no_read: Vec<PathBuf>,
    no_change: Vec<PathBuf>,
}

fn add(l: &mut Vec<PathBuf>, p: &Path) {
    if !l.iter().any(|x| x == p) {
        l.push(p.to_path_buf());
    }
}

impl Folders {
    fn take(&mut self, p: &Path, change: bool) {
        let k = &mut self.kept;
        let (now, yes, no) = if change { (&mut self.change, &mut k.change, &mut k.no_change) } else { (&mut self.read, &mut k.read, &mut k.no_read) };
        now.retain(|x| x != p);
        yes.retain(|x| x != p);
        add(no, p);
    }

    /// What may not be read may not be changed either, and it does not come back by itself.
    fn tidy(&mut self) {
        let lost: Vec<PathBuf> = self.change.iter().filter(|c| !self.read.iter().any(|r| c.starts_with(r))).cloned().collect();
        lost.iter().for_each(|c| self.take(c, true));
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else { return Ok(()) };
        let mut t = String::from("# Written by AgentOS: the folders that you allowed or removed in its windows. They change what config.yaml says.\n");
        for (name, l) in [("read", &self.kept.read), ("change", &self.kept.change), ("no_read", &self.kept.no_read), ("no_change", &self.kept.no_change)] {
            t += &format!("{name}: [{}]\n", l.iter().map(|p| json_str(&p.to_string_lossy())).collect::<Vec<_>>().join(", "));
        }
        let new = file.with_extension("new");
        let write = || {
            if let Some(d) = file.parent() {
                DirBuilder::new().recursive(true).mode(0o700).create(d)?;
            }
            let _ = std::fs::remove_file(&new);
            let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
            f.write_all(t.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&new, file)
        };
        write().map_err(|e: std::io::Error| format!("{}: {e}", file.display()))
    }
}

#[derive(Clone)]
pub struct Guard {
    pub home: PathBuf,
    /// The home folder as the system calls it; there may be a link in its path.
    given: PathBuf,
    /// Shared by all copies: a yes and a `Remove` work at once.
    folders: Arc<RwLock<Folders>>,
    /// Extra secret names from the config (parts of a file name, lower case).
    extra: Vec<String>,
}

impl Guard {
    pub fn new(home: &Path, folders: &[PathBuf], extra: &[String]) -> Guard {
        let given = home.to_path_buf();
        let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
        let mut read: Vec<PathBuf> = folders.iter().filter_map(|f| f.canonicalize().ok()).collect();
        read.sort();
        read.dedup();
        Guard { home, given, folders: Arc::new(RwLock::new(Folders { read, ..Folders::default() })), extra: extra.iter().map(|s| s.to_lowercase()).collect() }
    }

    fn now(&self) -> RwLockReadGuard<'_, Folders> {
        self.folders.read().unwrap_or_else(|p| p.into_inner())
    }

    fn edit(&self) -> RwLockWriteGuard<'_, Folders> {
        self.folders.write().unwrap_or_else(|p| p.into_inner())
    }

    /// The folders that may be read.
    pub fn roots(&self) -> Vec<PathBuf> {
        self.now().read.clone()
    }

    /// The folders where files may be changed.
    pub fn change_roots(&self) -> Vec<PathBuf> {
        self.now().change.clone()
    }

    /// Allows changes in these folders. Fails for one that is missing or that may not be read.
    pub fn allow_changes(&self, folders: &[PathBuf]) -> Result<(), String> {
        let mut all = Vec::new();
        for f in folders {
            let real = f.canonicalize().map_err(|e| format!("{}: {e}", f.display()))?;
            if !real.is_dir() || self.rules(&real).is_err() {
                return Err(format!("{} is not a folder inside `folders`", f.display()));
            }
            all.push(real);
        }
        self.edit().change = all;
        Ok(())
    }

    /// Reads what the user allowed and removed before, and keeps it there from now on. Each folder is
    /// checked again: it may be a link now, or the file was written by hand.
    pub fn keep_in(&self, file: &Path) -> Result<(), String> {
        let kept = match std::fs::read_to_string(file) {
            Ok(t) => serde_saphyr::from_str::<Kept>(&t).map_err(|e| format!("{}: {e}", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Kept::default()),
            Err(e) => Err(format!("{}: {e}", file.display())),
        };
        let mut l = self.edit();
        l.file = Some(file.to_path_buf());
        // Nobody knows what was removed, so nothing is allowed before the user says so again.
        let kept = kept.inspect_err(|_| {
            let _ = std::fs::rename(file, file.with_extension("broken"));
            let (r, c) = (l.read.clone(), l.change.clone());
            c.iter().for_each(|p| l.take(p, true));
            r.iter().for_each(|p| l.take(p, false));
        });
        if kept.is_err() {
            l.save()?;
        }
        let kept = kept?;
        for p in kept.read.iter().filter(|p| self.may_offer(p)) {
            add(&mut l.read, p);
        }
        for p in kept.change.iter().filter(|p| self.may_offer(p)) {
            add(&mut l.change, p);
        }
        l.read.retain(|p| !kept.no_read.contains(p));
        l.change.retain(|p| !kept.no_change.contains(p));
        l.kept = kept;
        let Folders { read, change, .. } = &mut *l;
        change.retain(|c| read.iter().any(|r| c.starts_with(r)));
        Ok(())
    }

    /// Could the user be asked for this folder? Never for the home folder itself, for one outside it, for
    /// a hidden one, for what looks like a secret, or through a link.
    fn may_offer(&self, f: &Path) -> bool {
        f.is_dir() && f.canonicalize().is_ok_and(|r| r == f) && f.strip_prefix(&self.home).is_ok_and(|r| !r.as_os_str().is_empty()) && self.open_names(f)
    }

    /// Inside the home folder, and no name on the way is hidden or looks like a secret.
    fn open_names(&self, p: &Path) -> bool {
        p.strip_prefix(&self.home).is_ok_and(|r| r.components().all(|c| matches!(&c, Component::Normal(n) if !self.secret_name(&n.to_string_lossy()))))
    }

    /// The folder to ask the user for, when `p` was refused because of its place: `p` itself if it is a
    /// folder to read, else the one that holds it.
    pub fn wish(&self, p: &Path, change: bool) -> Option<Wish> {
        let p = p.strip_prefix(&self.given).map_or_else(|_| p.to_path_buf(), |r| self.home.join(r));
        if !self.open_names(&p) {
            return None;
        }
        let folder = if change {
            // The folder for a new file may be missing itself; it is made by a change of its own.
            p.ancestors().skip(1).find(|f| f.exists())?
        } else if p.canonicalize().ok()? != p {
            return None;
        } else if p.is_dir() {
            &p
        } else {
            p.parent()?
        };
        self.may_offer(folder).then(|| Wish { folder: folder.to_path_buf(), change })
    }

    /// After the user's yes. `Err` = it is not allowed, or it holds only until the service stops.
    pub fn allow(&self, w: &Wish) -> Result<(), String> {
        if !self.may_offer(&w.folder) {
            return Err("the folder is not the same any more".into());
        }
        let mut l = self.edit();
        let may = |l: &[PathBuf]| l.iter().any(|r| w.folder.starts_with(r));
        if !may(&l.read) {
            add(&mut l.read, &w.folder);
            add(&mut l.kept.read, &w.folder);
            l.kept.no_read.retain(|x| *x != w.folder);
        }
        if w.change && !may(&l.change) {
            add(&mut l.change, &w.folder);
            add(&mut l.kept.change, &w.folder);
            l.kept.no_change.retain(|x| *x != w.folder);
        }
        l.save()
    }

    /// Takes a folder away again, also one of the settings. False when it is not in the list.
    pub fn remove(&self, p: &Path, change: bool) -> Result<bool, String> {
        let mut l = self.edit();
        let Some(p) = (if change { &l.change } else { &l.read }).iter().find(|x| *x == p).cloned() else { return Ok(false) };
        l.take(&p, change);
        l.tidy();
        l.save().map(|_| true)
    }

    /// `~/…` in the home folder, a trailing `/` for a folder.
    pub fn shown(&self, p: &Path, dir: bool) -> String {
        let s = match p.strip_prefix(&self.home) {
            Ok(r) if r.as_os_str().is_empty() => "~".to_string(),
            Ok(r) => format!("~/{}", r.display()),
            Err(_) => p.display().to_string(),
        };
        let s: String = s.chars().map(|c| if c.is_control() { '?' } else { c }).collect();
        if dir && !s.ends_with('/') { s + "/" } else { s }
    }

    /// The real place of something that is there or will be made: links in the folders above it are
    /// followed, the last name is not. `change` = it must be in a folder where changes are allowed.
    pub fn place(&self, p: &Path, change: bool) -> Result<PathBuf, Refused> {
        let may = |p: &Path| {
            self.rules(p)?;
            if change && !self.now().change.iter().any(|r| p.starts_with(r)) { Err(Refused::NoChange) } else { Ok(()) }
        };
        let (Some(name), Some(parent)) = (p.file_name(), p.parent()) else { return Err(Refused::Outside) };
        let real = match parent.canonicalize() {
            Ok(d) => d.join(name),
            Err(_) => return Err(may(&plain(p)).err().unwrap_or(Refused::NotFound)),
        };
        // The history keeps paths as text.
        if real.to_str().is_none() {
            return Err(Refused::NotFound);
        }
        may(&real).map(|_| real)
    }

    /// `~`, `~/x`, `x` (relative to home) or `/x` → absolute path, not resolved.
    pub fn expand(&self, p: &str) -> PathBuf {
        let p = p.trim();
        if p == "~" {
            self.home.clone()
        } else if let Some(rest) = p.strip_prefix("~/") {
            self.home.join(rest)
        } else {
            self.home.join(p) // an absolute `p` replaces the home folder
        }
    }

    /// The rules on a path without symlinks or `..`.
    fn rules(&self, real: &Path) -> Result<(), Refused> {
        let l = self.now();
        let Some(root) = l.read.iter().find(|r| real.starts_with(r)) else { return Err(Refused::Outside) };
        let inside = real.strip_prefix(root).unwrap_or(real);
        if inside.components().any(|c| self.secret_name(&c.as_os_str().to_string_lossy())) {
            return Err(Refused::Secret);
        }
        Ok(())
    }

    /// A file or folder name the assistant never sees.
    pub fn secret_name(&self, name: &str) -> bool {
        let n = name.to_lowercase();
        let parts = ["password", "passwd", "passphrase", "secret", "credential", "api-key", "api_key", "apikey", "private-key", "private_key", "keys.local", "id_rsa", "id_ed25519", "id_ecdsa"];
        let ends = [".pem", ".key", ".p12", ".pfx", ".kdbx", ".kdb", ".gpg", ".pgp", ".jks", ".keystore", ".ppk", ".ovpn", ".local.md", ".env"];
        n.starts_with('.') || parts.iter().any(|p| n.contains(p)) || ends.iter().any(|e| n.ends_with(e)) || self.extra.iter().any(|e| n.contains(e.as_str()))
    }

    /// The real path, if the assistant may read it.
    pub fn check(&self, p: &Path) -> Result<PathBuf, Refused> {
        match p.canonicalize() {
            Ok(real) => self.rules(&real).map(|_| real),
            // Do not tell whether something exists outside the allowed folders.
            Err(_) => Err(self.rules(&plain(p)).err().unwrap_or(Refused::NotFound)),
        }
    }

    /// Opens a file and checks the path of the file that was really opened, so a swap between the
    /// check and the open does not help.
    pub fn open(&self, p: &Path) -> Result<(File, PathBuf), Refused> {
        let real = self.check(p)?;
        let f = OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(&real).map_err(|_| Refused::NotFound)?;
        let opened = std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).map_err(|_| Refused::NotFound)?;
        self.rules(&opened)?;
        Ok((f, opened))
    }
}

/// Removes `.` and `..` by text only (for paths that do not exist).
fn plain(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// Text that holds a private key, whatever the file is called.
pub fn holds_private_key(text: &str) -> bool {
    text.lines().any(|l| l.contains("-----BEGIN") && l.contains("PRIVATE KEY"))
}
