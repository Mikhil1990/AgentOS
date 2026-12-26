//! Starts and stops `llama-server`. It listens on 127.0.0.1 only.

use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::config::{Config, tilde, xdg};

const LOAD_LIMIT: Duration = Duration::from_secs(180);

pub enum LoadError {
    Cancelled,
    /// Another program holds the model lock.
    Busy,
    /// Not enough free memory; the text says which.
    NoRoom(String),
    Failed(String),
}

/// Lock files that all AgentOS programs of this user share (D68). Only one model fits on the graphics card.
/// `model` is held by the model server itself, so it is free exactly when that server is gone, also
/// after a crash. `wait` is held, shared, by whoever waits for `model`.
fn lock_file(name: &str) -> std::io::Result<File> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    File::options().create(true).truncate(false).read(true).write(true).open(dir.join(format!("agentos-{name}.lock")))
}

fn held(name: &str) -> bool {
    lock_file(name).is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Another program holds the model.
pub fn taken() -> bool {
    held("model")
}

/// Another program waits for the model.
pub fn wanted() -> bool {
    held("wait")
}

/// Tells the holder of the model that we wait, until the file is dropped.
pub fn wait_sign() -> Option<File> {
    lock_file("wait").ok().filter(|f| f.try_lock_shared().is_ok())
}

/// Free memory of the graphics card in MiB; `None` when it cannot be read.
fn free_gpu() -> Option<u64> {
    let o = Command::new("nvidia-smi").args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().next()?.trim().parse().ok()
}

fn free_ram() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib: u64 = t.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kib / 1024)
}

/// Why the model cannot be loaded now. Memory that cannot be read does not stop the load.
pub fn no_room(c: &Config) -> Option<String> {
    let short = |what: &str, need: Option<u64>, free: &dyn Fn() -> Option<u64>| {
        let need = need?;
        let free = free().filter(|f| *f < need)?;
        Some(format!("{what} has {:.1} GB free and the model needs {:.1} GB. Close a program that uses it.", free as f64 / 1024.0, need as f64 / 1024.0))
    };
    short("The graphics card", c.needs_gpu_mib, &free_gpu).or_else(|| short("The main memory", c.needs_ram_mib, &free_ram))
}

pub struct Llama {
    child: Option<Child>,
    pub addr: SocketAddr,
}

impl Llama {
    pub fn new(port: u16) -> Llama {
        Llama { child: None, addr: (Ipv4Addr::LOCALHOST, port).into() }
    }

    /// A stand-in that listens there already.
    #[cfg(test)]
    pub fn for_tests(addr: SocketAddr) -> Llama {
        Llama { child: Some(Command::new("sleep").arg("120").spawn().unwrap()), addr }
    }

    pub fn running(&mut self) -> bool {
        let alive = self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !alive {
            self.child = None;
        }
        alive
    }

    /// Starts the model server if it does not run.
    pub fn start(&mut self, c: &Config) -> Result<(), LoadError> {
        let failed = |s: String| LoadError::Failed(s);
        if !self.running() {
            let lock = lock_file("model").map_err(|e| failed(format!("model lock: {e}")))?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Err(LoadError::Busy),
                Err(TryLockError::Error(e)) => return Err(failed(format!("model lock: {e}"))),
            }
            if let Some(why) = no_room(c) {
                return Err(LoadError::NoRoom(why));
            }
            if TcpStream::connect_timeout(&self.addr, Duration::from_millis(200)).is_ok() {
                return Err(failed(format!("Another program uses port {}.", self.addr.port())));
            }
            for f in [&c.server, &c.model].into_iter().chain(&c.adapter) {
                if !tilde(f).exists() {
                    return Err(failed(format!("File not found: {f}")));
                }
            }
            let dir = xdg("XDG_STATE_HOME", ".local/state");
            std::fs::create_dir_all(&dir).map_err(|e| failed(e.to_string()))?;
            let log = File::create(dir.join("llama-server.log")).map_err(|e| failed(e.to_string()))?;
            let mut cmd = Command::new(tilde(&c.server));
            cmd.arg("-m").arg(tilde(&c.model)).args(["--jinja", "--host", "127.0.0.1", "--port", &c.port.to_string()]);
            if let Some(a) = &c.adapter {
                cmd.arg("--lora").arg(tilde(a));
            }
            if let Some(t) = &c.template_options {
                cmd.args(["--chat-template-kwargs", t]);
            }
            let libs: Vec<String> = c.library_folders.iter().map(|l| tilde(l).to_string_lossy().into_owned()).collect();
            if !libs.is_empty() {
                cmd.env("LD_LIBRARY_PATH", libs.join(":"));
            }
            // The server inherits the lock as its (empty) input and keeps it until it ends.
            cmd.args(&c.server_args).stdin(lock).stderr(log.try_clone().map_err(|e| failed(e.to_string()))?).stdout(log);
            self.child = Some(cmd.spawn().map_err(|e| failed(format!("{}: {e}", c.server)))?);
        }
        Ok(())
    }

    /// Waits until the model can answer. A cancel stops the wait, not the load.
    pub fn ready(&mut self, cancel: &AtomicBool) -> Result<(), LoadError> {
        let failed = |s: String| LoadError::Failed(s);
        let t = Instant::now();
        while !self.healthy() {
            if !self.running() {
                return Err(failed("The model server stopped while loading. See ~/.local/state/agentos/llama-server.log.".into()));
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(LoadError::Cancelled);
            }
            if t.elapsed() > LOAD_LIMIT {
                self.stop();
                return Err(failed(format!("The model did not load in {} s.", LOAD_LIMIT.as_secs())));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn healthy(&self) -> bool {
        let Ok(mut s) = TcpStream::connect_timeout(&self.addr, Duration::from_millis(300)) else { return false };
        let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut out = String::new();
        s.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_ok() && s.read_to_string(&mut out).is_ok() && out.starts_with("HTTP/1.1 200")
    }

    /// After a failed answer: a server that died or hangs is ended for good, so that the next request
    /// starts a new one. A server that is dying can still count as running.
    pub fn clean_up(&mut self) {
        if !self.healthy() {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Llama {
    fn drop(&mut self) {
        self.stop();
    }
}
