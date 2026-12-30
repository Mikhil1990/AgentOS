//! Asks the user before a change (D70). The service starts the question window itself and hears the
//! answer over a private socket pair, so nothing on D-Bus can say yes. A socket, not a pipe: other
//! programs of the same user can open a pipe through /proc and write into it.
//!
//! What this does not stop: a program of the same user can change the files itself, replace our
//! programs, or make a virtual mouse and click.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::changes::{escape, visible};

/// More of a text than this is not shown, and the question says so.
pub const MAX_TEXT: usize = 20_000;
const POLL: Duration = Duration::from_millis(100);

/// What the question window may know of our environment. Nothing that loads code into it.
const ENV: [&str; 9] = ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "XDG_CONFIG_HOME", "XDG_DATA_DIRS", "XDG_CURRENT_DESKTOP"];

pub enum Said {
    Nothing,
    Yes,
    /// Yes, and to all that this request still wants (D98).
    All,
    No,
    /// The window is gone without an answer.
    Closed,
}

pub struct Question {
    program: PathBuf,
    text: String,
    /// Its look.
    pub dark: bool,
    window: Option<(Child, UnixStream, Vec<u8>)>,
}

/// The lines the window reads: a letter, a tab, the text. `.` ends it.
pub fn text(title: &str, rows: &[(String, String)], texts: &[(String, String)], request: &str, program: &str) -> String {
    let mut out = format!("T\t{}\n", escape(title));
    for (k, v) in rows {
        out += &format!("K\t{}\nV\t{}\n", escape(k), escape(v));
    }
    for (k, v) in texts {
        let mut t: String = visible(v, true).chars().take(MAX_TEXT).collect();
        let more = visible(v, true).chars().count().saturating_sub(MAX_TEXT);
        if v.is_empty() {
            t = "(empty)".into();
        }
        out += &format!("L\t{}\nB\t{}\n", escape(k), escape(&t));
        if more > 0 {
            out += &format!("W\t{more} more characters are not shown here.\n");
        }
    }
    if program != "agentos" {
        out += &format!("W\tThe request came from another program: {}\n", escape(&visible(if program.is_empty() { "unknown" } else { program }, false)));
    }
    let short: String = visible(request, false).chars().take(500).collect();
    out + &format!("R\t{}\n.\n", escape(&short))
}

impl Question {
    pub fn new(program: PathBuf, text: String) -> Question {
        Question { program, text, dark: false, window: None }
    }

    /// Opens the window; `token` lets the desktop give it the focus.
    pub fn open(&mut self, token: &str) -> Result<(), String> {
        let say = |e: std::io::Error| format!("The question window did not start: {}: {e}", self.program.display());
        let (mut ours, theirs) = UnixStream::pair().map_err(say)?;
        let mut c = Command::new(&self.program);
        c.env_clear().envs(ENV.iter().filter_map(|k| std::env::var_os(k).map(|v| (k, v))));
        if !token.is_empty() {
            c.env("XDG_ACTIVATION_TOKEN", token);
        }
        let child = c.stdin(Stdio::from(OwnedFd::from(theirs))).stdout(Stdio::null()).spawn().map_err(say)?;
        // `c` still holds the other end; without this we would never see the window close.
        drop(c);
        let _ = ours.set_read_timeout(Some(POLL));
        let _ = ours.set_write_timeout(Some(Duration::from_secs(5)));
        let sent = ours.write_all(format!("S\t{}\n{}", if self.dark { "dark" } else { "light" }, self.text).as_bytes());
        self.window = Some((child, ours, Vec::new()));
        sent.map_err(say)
    }

    /// Waits a moment for an answer.
    pub fn listen(&mut self) -> Said {
        let Some((_, s, got)) = &mut self.window else {
            std::thread::sleep(POLL);
            return Said::Nothing;
        };
        let mut buf = [0; 64];
        let end = match s.read(&mut buf) {
            Ok(0) => true,
            Ok(n) => {
                got.extend_from_slice(&buf[..n]);
                false
            }
            Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted),
        };
        let said = match got.as_slice() {
            b"allow\n" => Said::Yes,
            b"all\n" => Said::All,
            b"deny\n" => Said::No,
            _ if end || got.len() > 16 => Said::Closed,
            _ => return Said::Nothing,
        };
        self.close();
        said
    }

    pub fn close(&mut self) {
        if let Some((mut c, s, _)) = self.window.take() {
            drop(s);
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        self.close();
    }
}

/// Other programs of the same user can no longer look into this process or take its open files.
pub fn lock_process() {
    // SAFETY: plain integer arguments, no memory is touched.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        eprintln!("this process stays readable for other programs: {}", std::io::Error::last_os_error());
    }
}
