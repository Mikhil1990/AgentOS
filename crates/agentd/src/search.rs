//! Web search through SearXNG (AGPL-3.0), a program of its own in a container on this computer (D82). It
//! asks several search sites and merges what they say. It runs only while it is needed.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::browser::{Hit, address};
use crate::config::{Config, xdg};
use crate::tool::{Broken, MAX_MEMORY, run};

const START_LIMIT: Duration = Duration::from_secs(40);
const LIMIT: Duration = Duration::from_secs(30);
/// Without a search for so long it is stopped, to give its memory back.
const QUIET: Duration = Duration::from_secs(300);
const UNIT: &str = "agentos-search";

pub type Shared = Arc<Mutex<Search>>;

pub struct Search {
    image: String,
    port: u16,
    /// Holds its settings file.
    home: PathBuf,
    last: Instant,
}

/// What came back: the results, and the search sites that gave no answer, with their reason.
pub struct Found {
    pub hits: Vec<Hit>,
    pub silent: Vec<String>,
}

impl Search {
    /// `None` when the settings name no image.
    pub fn new(c: &Config) -> Option<Search> {
        Some(Search { image: c.searxng.clone()?, port: c.searxng_port, home: xdg("XDG_DATA_HOME", ".local/share").join("search"), last: Instant::now() })
    }

    #[cfg(test)]
    pub fn for_tests(port: u16) -> Search {
        Search { image: "none".into(), port, home: std::env::temp_dir(), last: Instant::now() }
    }

    fn ask(&self, path: &str, args: &[&str], input: &[u8], cancel: &AtomicBool) -> Result<Vec<u8>, Broken> {
        let mut c = Command::new("/usr/bin/curl");
        c.args(["-q", "-s", "-f", "--noproxy", "*", "--max-time", "28"]).args(args).arg(format!("http://127.0.0.1:{}{path}", self.port));
        match run(&mut c, input, MAX_MEMORY, LIMIT, cancel)? {
            (0, b) => Ok(b),
            (n, _) => Err(Broken::Failed(format!("curl ended with {n}"))),
        }
    }

    fn up(&self, cancel: &AtomicBool) -> bool {
        self.ask("/healthz", &[], &[], cancel).is_ok()
    }

    fn start(&self, cancel: &AtomicBool) -> Result<(), Broken> {
        if self.up(cancel) {
            return Ok(());
        }
        let say = |e: std::io::Error| Broken::Failed(format!("search: {e}"));
        DirBuilder::new().recursive(true).mode(0o700).create(&self.home).map_err(say)?;
        let mut b = [0; 24];
        fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(say)?;
        let key: String = b.iter().map(|b| format!("{b:02x}")).collect();
        let text = format!("use_default_settings: true\ngeneral: {{enable_metrics: false}}\nsearch: {{formats: [html, json], safe_search: 1}}\nserver: {{secret_key: \"{key}\", limiter: false, image_proxy: false}}\n");
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(self.home.join("settings.yml")).map_err(say)?;
        f.write_all(text.as_bytes()).map_err(say)?;
        stop();
        // Through systemd: podman needs rights that our service has given up, and it ends with our service.
        let mut c = Command::new("/usr/bin/systemd-run");
        c.args(["--user", "--quiet", "--collect", "--unit", UNIT, "-p", "BindsTo=agentos-agentd.service", "-p", "After=agentos-agentd.service", "-p", "TimeoutStopSec=8"]);
        c.args(["/usr/bin/podman", "run", "--rm", "--replace", "--name", UNIT, "--pull", "never", "--memory", "400m", "--memory-swap", "400m", "--security-opt", "no-new-privileges", "--log-driver", "none", "-e", "GRANIAN_WORKERS=1"]);
        c.args(["-p", &format!("127.0.0.1:{}:8080", self.port), "-v", &format!("{}:/etc/searxng:Z", self.home.display()), &self.image]);
        match run(&mut c, &[], MAX_MEMORY, LIMIT, cancel)? {
            (0, _) => {}
            (n, _) => return Err(Broken::Failed(format!("systemd-run ended with {n}"))),
        }
        let t = Instant::now();
        while !self.up(cancel) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Broken::Cancelled);
            }
            if t.elapsed() > START_LIMIT {
                stop();
                return Err(Broken::Failed("SearXNG did not start; is its image there? (scripts/get-searxng.sh)".into()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    pub fn find(&mut self, words: &str, cancel: &AtomicBool) -> Result<Found, Broken> {
        self.start(cancel)?;
        // Through standard input: the words do not stand in the list of processes.
        let b = self.ask("/search", &["--data-urlencode", "q@-", "--data", "format=json"], words.as_bytes(), cancel);
        self.last = Instant::now();
        let v: Value = serde_json::from_slice(&b?).map_err(|e| Broken::Failed(format!("no readable answer: {e}")))?;
        let s = |r: &Value, k: &str| r[k].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let hits = list("results").iter().filter_map(|r| address(r["url"].as_str()?).ok().filter(|a| !a.private()).map(|a| Hit { title: s(r, "title"), url: a.text, snippet: s(r, "content") })).collect();
        let silent = list("unresponsive_engines").iter().map(|e| format!("{}: {}", e[0].as_str().unwrap_or("?"), e[1].as_str().unwrap_or("?"))).collect();
        Ok(Found { hits, silent })
    }
}

/// Stops it when nobody has searched for a while.
pub fn stop_when_quiet(s: &Shared) {
    let s = s.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUIET + Duration::from_secs(1));
        let l = s.lock().unwrap_or_else(|p| p.into_inner());
        if l.last.elapsed() >= QUIET {
            stop();
        }
    });
}

fn stop() {
    let _ = run(Command::new("/usr/bin/systemctl").args(["--user", "--quiet", "stop", UNIT]), &[], MAX_MEMORY, LIMIT, &AtomicBool::new(false));
}
