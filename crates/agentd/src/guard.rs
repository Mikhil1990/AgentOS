//! Which paths the assistant may read and change. The real path is resolved first and then checked, so `..`
//! and symlinks cannot leave the allowed folders. Secrets are refused on reads too (04).

use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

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

#[derive(Clone)]
pub struct Guard {
    pub home: PathBuf,
    /// Real paths of the allowed folders.
    pub roots: Vec<PathBuf>,
    /// Real paths of the folders where files may be changed; each lies in a readable one.
    pub change_roots: Vec<PathBuf>,
    /// Extra secret names from the config (parts of a file name, lower case).
    extra: Vec<String>,
}

impl Guard {
    pub fn new(home: &Path, folders: &[PathBuf], extra: &[String]) -> Guard {
        let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
        let mut roots: Vec<PathBuf> = folders.iter().filter_map(|f| f.canonicalize().ok()).collect();
        roots.sort();
        roots.dedup();
        Guard { home, roots, change_roots: Vec::new(), extra: extra.iter().map(|s| s.to_lowercase()).collect() }
    }

    /// Allows changes in these folders. Fails for one that is missing or that may not be read.
    pub fn allow_changes(&mut self, folders: &[PathBuf]) -> Result<(), String> {
        for f in folders {
            let real = f.canonicalize().map_err(|e| format!("{}: {e}", f.display()))?;
            if !real.is_dir() || self.rules(&real).is_err() {
                return Err(format!("{} is not a folder inside `folders`", f.display()));
            }
            self.change_roots.push(real);
        }
        Ok(())
    }

    /// The real place of something that is there or will be made: links in the folders above it are
    /// followed, the last name is not. `change` = it must be in a folder where changes are allowed.
    pub fn place(&self, p: &Path, change: bool) -> Result<PathBuf, Refused> {
        let may = |p: &Path| {
            self.rules(p)?;
            if change && !self.change_roots.iter().any(|r| p.starts_with(r)) { Err(Refused::NoChange) } else { Ok(()) }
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
        let Some(root) = self.roots.iter().find(|r| real.starts_with(r)) else { return Err(Refused::Outside) };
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
