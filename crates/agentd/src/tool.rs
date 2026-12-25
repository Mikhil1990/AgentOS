//! Runs one command of a helper program (agent-browser, Himalaya, Calendula): never through a
//! shell, with a limit for time, memory and output.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::{tilde, xdg};

pub const MAX_MEMORY: u64 = 1_500_000_000;
const MAX_OUT: u64 = 20_000_000;
/// A slow mail server, or a large mailbox.
const HELPER_LIMIT: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub enum Broken {
    Late,
    Cancelled,
    TooMuch,
    Failed(String),
}

/// Its exit code and what it wrote. `input` goes to its standard input.
pub fn run(cmd: &mut Command, input: &[u8], memory: u64, limit: Duration, cancel: &AtomicBool) -> Result<(i32, Vec<u8>), Broken> {
    let say = |e: std::io::Error| Broken::Failed(e.to_string());
    cmd.stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: setrlimit is async-signal-safe and gets a valid struct.
    unsafe {
        cmd.pre_exec(move || {
            let l = libc::rlimit { rlim_cur: memory, rlim_max: memory };
            if libc::setrlimit(libc::RLIMIT_DATA, &l) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        });
    }
    let mut child = cmd.spawn().map_err(say)?;
    if let Some(mut s) = child.stdin.take() {
        let b = input.to_vec();
        std::thread::spawn(move || {
            let _ = s.write_all(&b);
        });
    }
    let (out, got) = channel();
    if let Some(s) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let r = s.take(MAX_OUT).read_to_end(&mut b);
            let _ = out.send(r.map(|_| b));
        });
    }
    let t = Instant::now();
    let mut text = None;
    let end = loop {
        if text.is_none() {
            text = got.recv_timeout(Duration::from_millis(50)).ok();
        }
        // All was written; the program ends by itself right after.
        if text.is_some() {
            match child.try_wait() {
                Ok(Some(s)) => break Ok(s.code().unwrap_or(-1)),
                Ok(None) if t.elapsed() <= limit => std::thread::sleep(Duration::from_millis(2)),
                Ok(None) => {}
                Err(e) => break Err(say(e)),
            }
        }
        if cancel.load(Ordering::Relaxed) {
            break Err(Broken::Cancelled);
        }
        if t.elapsed() > limit {
            break Err(Broken::Late);
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    let code = end?;
    let text = text.ok_or(Broken::Late)?.map_err(say)?;
    if text.len() as u64 >= MAX_OUT { Err(Broken::TooMuch) } else { Ok((code, text)) }
}

/// Himalaya or Calendula: the program and its settings file, which names the account.
#[derive(Clone)]
pub struct Helper {
    pub program: PathBuf,
    pub config: PathBuf,
    pub ipv4_only: bool,
}

/// Why a helper did not do it: its own code and words, for the record.
#[derive(Debug)]
pub enum Trouble {
    Said { code: String, text: String },
    Broken(Broken),
}

impl Helper {
    /// `None` = the settings do not name the program.
    pub fn new(program: Option<&String>, config: Option<&String>, usual: &str) -> Option<Result<Helper, String>> {
        let h = Helper { program: tilde(program?), config: config.map_or_else(|| xdg("XDG_CONFIG_HOME", ".config").join(usual), |c| tilde(c)), ipv4_only: false };
        let gone = [&h.program, &h.config].into_iter().find(|p| !p.is_file()).map(|p| format!("{} is missing", p.display()));
        Some(gone.map_or(Ok(h), Err))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(&self.program);
        c.arg("-c").arg(&self.config).args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8");
        // The last two are for a password that lies in the keyring.
        for k in ["HOME", "TZ", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        if self.ipv4_only {
            // SAFETY: only system calls, and the filter lives as long as the call.
            unsafe { c.pre_exec(no_ipv6) };
        }
        c
    }

    /// The JSON answer. Exit code 3 = a part of it failed; `errors` in the answer says what.
    pub fn json(&self, args: &[&str], input: &[u8], cancel: &AtomicBool) -> Result<Value, Trouble> {
        let mut all = vec!["--json"];
        all.extend(args);
        let (code, text) = run(&mut self.command(&all), input, MAX_MEMORY, HELPER_LIMIT, cancel).map_err(Trouble::Broken)?;
        let v: Value = serde_json::from_slice(&text).map_err(|e| Trouble::Broken(Broken::Failed(format!("no readable answer: {e}"))))?;
        if [0, 3].contains(&code) {
            return Ok(v);
        }
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let more: String = v["sources"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|x| format!(": {x}")).collect();
        Err(Trouble::Said { code: s("code"), text: s("error") + &more })
    }

    /// The bytes it writes.
    pub fn bytes(&self, args: &[&str], input: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, Trouble> {
        match run(&mut self.command(args), input, MAX_MEMORY, HELPER_LIMIT, cancel).map_err(Trouble::Broken)? {
            (0, b) => Ok(b),
            (c, _) => Err(Trouble::Said { code: String::new(), text: format!("it ended with code {c}") }),
        }
    }
}

/// From here on the process gets no IPv6 connection: `socket` answers that there is none.
fn no_ipv6() -> std::io::Result<()> {
    const LOAD: u16 = (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16;
    const SAME: u16 = (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16;
    const END: u16 = (libc::BPF_RET | libc::BPF_K) as u16;
    let op = |code, jt, jf, k| libc::sock_filter { code, jt, jf, k };
    // The number of the call is at 0 and its first argument at 16 in `seccomp_data`.
    let mut f = [
        op(LOAD, 0, 0, 0),
        op(SAME, 0, 3, libc::SYS_socket as u32),
        op(LOAD, 0, 0, 16),
        op(SAME, 0, 1, libc::AF_INET6 as u32),
        op(END, 0, 0, libc::SECCOMP_RET_ERRNO | libc::EAFNOSUPPORT as u32),
        op(END, 0, 0, libc::SECCOMP_RET_ALLOW),
    ];
    let p = libc::sock_fprog { len: f.len() as u16, filter: f.as_mut_ptr() };
    // SAFETY: `p` points to `f`, and both are there until the end.
    let ok = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0 && libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &p) == 0 };
    if ok { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

/// Says whether a mail or an event is still the same.
pub fn digest(b: &[u8]) -> String {
    format!("{}:{:x}", b.len(), b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ *x as u64).wrapping_mul(0x100_0000_01b3)))
}
