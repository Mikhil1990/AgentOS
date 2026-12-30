//! The browser: a Firefox of our own beside the user's, run through agent-browser (D75). Firefox has
//! its own profile, which stays between uses, and starts when the first page is opened. Everything
//! that comes from a page is text of strangers: it goes into `text` and `data`, never into a hint.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::{Config, tilde, xdg};
use crate::tool::{Broken, MAX_MEMORY, run};
use crate::aside::version;

/// One command, and the start of Firefox.
const LIMIT: Duration = Duration::from_secs(30);
/// So long the tool itself waits for a page.
const PAGE_LIMIT_MS: &str = "20000";
const CLOSE_LIMIT: Duration = Duration::from_secs(4);
/// So long a page without any text gets to show some.
const TEXT_WAIT: Duration = Duration::from_secs(3);
const FIND_WAIT: Duration = Duration::from_secs(8);
/// The results on the search page, without the advertisements.
/// or `person` when the site wants proof that a person searches.
const RESULTS: &str = r#"document.querySelector('[data-testid="anomaly-modal"]')?"person":JSON.stringify([...document.querySelectorAll('article[data-testid="result"]')].map(a=>{const t=a.querySelector('[data-testid="result-title-a"]'),s=a.querySelector('[data-result="snippet"]');return{title:t?t.innerText:"",url:t?t.href:"",snippet:s?s.innerText:""}}))"#;
const MAX_ADDRESS: usize = 2000;
/// So many elements are looked through for what keeps a form from going on.
const MAX_POINTS: usize = 1000;
/// Firefox gets this answer from the rule file for this PC and the home network.
const REFUSED: &str = "PROXY_CONNECTION_REFUSED";

/// Written before each start, so a changed setting does not stay.
const PREFS: &str = r#"user_pref("network.proxy.type", 2);
user_pref("network.proxy.autoconfig_url", "file://{profile}/net.pac");
user_pref("network.proxy.allow_hijacking_localhost", true);
user_pref("network.proxy.failover_direct", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.formfill.enable", false);
user_pref("browser.sessionstore.privacy_level", 2);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
"#;

/// Firefox asks this for every address, also after a redirect and for the parts of a page. A
/// connection to this PC or the home network is sent to a port where nobody listens.
const PAC: &str = r#"function FindProxyForURL(url, host) {
  var stop = "PROXY 127.0.0.1:9", h = host.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
  if (h.indexOf(".") < 0 && h.indexOf(":") < 0) return stop;
  if (/\.(local|localhost|internal|lan|home\.arpa)$/.test(h)) return stop;
  var ip = h.indexOf(":") >= 0 ? h : dnsResolve(h);
  if (!ip) return "DIRECT";
  if (ip.indexOf(":") >= 0) return /^(::|f[cdef]|64:ff9b:)/i.test(ip) ? stop : "DIRECT";
  var p = ip.split("."), a = +p[0], b = +p[1];
  return a == 0 || a == 10 || a == 127 || a >= 224 || (a == 100 && b >= 64 && b < 128) || (a == 169 && b == 254) || (a == 172 && b >= 16 && b < 32) || (a == 192 && b == 168) ? stop : "DIRECT";
}
"#;

pub type Shared = Arc<Mutex<Browser>>;

/// Why something in the browser did not work.
#[derive(Debug, PartialEq)]
pub enum Fail {
    /// No such tab, or no browser at all.
    NoTab,
    /// The address, or where it led to, is this PC or the home network.
    Private,
    Late,
    Cancelled,
    /// The page or the element is not the one that the model saw.
    Changed,
    /// The search site wants proof that a person searches; the address of the search.
    Person(String),
    /// From the tool or from Firefox; may hold text of a page, so it is only for the record.
    Tool(String),
    /// A list has no line with exactly this text, or more than one. The lines that it shows.
    NoOption(Vec<String>),
    /// The keyring has no saved password, or is locked.
    NoPassword,
    /// A secret value of the vault is not there any more (D104).
    NoSecret,
    /// The element is switched off, also after a moment.
    Disabled,
}

/// Prints the password that the user saved; made with `secret-tool store` and the same words.
fn keyring() -> Vec<String> {
    ["secret-tool", "lookup", "service", "agentos-password", "name", "general"].map(String::from).to_vec()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    /// The name in the tool; it changes when the tool connects again.
    id: String,
    /// The name in Firefox; it stays as long as the tab.
    pub target: String,
    pub title: String,
    pub url: String,
    /// The tab the tool works in.
    pub current: bool,
}

pub struct Page {
    pub tab: Tab,
    /// The number the server answered with, as 404.
    pub status: Option<u64>,
}

/// One result of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

pub struct Element {
    /// See `Spot`.
    pub place: String,
    pub role: &'static str,
    pub label: String,
    pub state: State,
}

/// How an element is now (D101). `None` = it cannot be seen. What stands in a field is only there to
/// compare it, so this has no `Debug`, and nothing of it but `flags` leaves the program.
#[derive(Clone, Default)]
pub struct State {
    pub required: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
    pub empty: Option<bool>,
    /// A text stands there, but the page has no value: it did not take it.
    pub untaken: bool,
    /// The page shows an error there; its text, which may be empty.
    pub error: Option<String>,
    /// How the field wants its value: a pattern, or what it shows while it is empty.
    pub format: Option<String>,
    /// The question of the group that a choice stands in.
    pub group: Option<String>,
    value: Option<String>,
}

fn letters(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn headings(snapshot: &Value) -> Vec<String> {
    snapshot["snapshot"].as_str().unwrap_or("").lines().filter_map(node).filter(|n| n.1 == "heading" && !n.2.is_empty()).map(|n| n.2).collect()
}

/// A look at a whole page: enough to know it again, and to see what is missing.
#[derive(Clone)]
pub struct Outline {
    pub url: String,
    pub headings: Vec<String>,
    pub items: Vec<Item>,
}

#[derive(Clone)]
pub struct Item {
    pub role: &'static str,
    pub label: String,
    pub list: bool,
    pub state: State,
}

/// What is wrong with a field that the page marks.
pub const SHOWS_ERROR: &str = "the page shows an error";

impl Outline {
    /// Nothing keeps it from going on, as far as can be seen.
    pub fn ready(&self) -> bool {
        self.items.iter().all(|i| i.state.problem().is_none())
    }

    /// The same, but an error may still stand there: many pages look at a field again only when the button is pressed.
    pub fn may_go(&self) -> bool {
        self.items.iter().all(|i| i.state.problem().is_none_or(|p| p == SHOWS_ERROR))
    }
}

impl State {
    /// Letters and digits of what stands there, to see that it is another text now. It leaves the program nowhere.
    pub fn letters(&self) -> Option<String> {
        self.value.as_deref().map(letters)
    }

    /// What is not as usual, for the model. A field without `empty` is filled.
    pub fn flags(&self, role: &str, label: &str) -> String {
        let mut l: Vec<String> = Vec::new();
        let mut add = |yes: bool, t: &str| l.extend(yes.then(|| t.to_string()));
        add(self.required, "required");
        add(self.empty == Some(true), "empty");
        add(self.checked == Some(true), "checked");
        add(self.required && self.checked == Some(false), "not checked");
        add(self.disabled, "disabled");
        add(self.untaken, "not taken by the page");
        add(role == "field" && self.empty.is_none(), "cannot see if it is filled");
        // These never say more than that.
        let quiet = role != "field" && role != "checkbox" || id_number(label);
        let clean = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(e) = &self.error {
            l.push(if quiet || e.is_empty() { "error".into() } else { format!("error: {}", clean(e)) });
        }
        if let Some(f) = self.format.as_deref().map(clean).filter(|f| !quiet && !f.is_empty() && f != label) {
            l.push(format!("format: {f}"));
        }
        l.join(", ")
    }

    /// Why a form may not go on because of it.
    pub fn problem(&self) -> Option<&'static str> {
        Some(match () {
            () if self.untaken => "not taken by the page",
            () if self.required && self.empty == Some(true) => "required and empty",
            () if self.required && self.checked == Some(false) => "required and not checked",
            () if self.error.is_some() => SHOWS_ERROR,
            () => return None,
        })
    }

    /// After it was filled: what is wrong. `None` = the page has it.
    fn wrong(&self, a: &Act) -> Option<&'static str> {
        let other = |text: &str| self.value.as_ref().is_some_and(|v| letters(v) != letters(text));
        match a {
            Act::Click => return None,
            Act::Check { on } => return match self.checked {
                Some(c) if c == *on => None,
                Some(_) => Some("not taken by the page"),
                None => Some("cannot be seen"),
            },
            // Many pages take a file and empty its place again; the answer says to look.
            Act::Send { .. } => return None,
            Act::Type { text, .. } if text.trim().is_empty() => return (self.empty != Some(true)).then_some("not empty"),
            _ => {}
        }
        Some(match (self.empty, a) {
            _ if self.untaken => "not taken by the page",
            (Some(true), _) => "not taken by the page",
            _ if self.error.is_some() => SHOWS_ERROR,
            (None, Act::Pick { text, .. }) if !other(text) => return None,
            (None, _) => "cannot be seen",
            // A list may show another text than it was asked for; a date may be written in another way.
            (_, Act::Type { text, list: false, .. }) if other(text) && !self.format.as_deref().is_some_and(|f| crate::dates::fit("2000-01-31", f) != crate::dates::Fit::No) => "the page changed the text",
            _ => return None,
        })
    }
}

/// An element as the model saw it.
#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    pub target: String,
    /// Which of the elements with this label, and of how many: `2/3`. The numbers of the tool do
    /// not last: it forgets them when another tab is read.
    pub place: String,
    pub url: String,
    pub role: String,
    pub label: String,
}

impl Spot {
    /// One line for each part; a label can hold line breaks, so it is last.
    pub fn key(&self) -> String {
        [&self.target, &self.place, &self.url, &self.role, &self.label].map(String::as_str).join("\n")
    }
    pub fn from_key(k: &str) -> Option<Spot> {
        let mut p = k.splitn(5, '\n').map(str::to_string);
        Some(Spot { target: p.next()?, place: p.next()?, url: p.next()?, role: p.next()?, label: p.next()? })
    }
}

/// What the element really is, for the question.
#[derive(Debug, Clone, PartialEq)]
pub struct Aim {
    pub title: String,
    /// What stands on it. The label can say something else.
    pub text: String,
    pub leads_to: Option<String>,
    /// It is in a frame, which can belong to another site.
    pub framed: bool,
    /// A list to choose from, not a field to write in.
    pub list: bool,
    /// It opens a list that the page draws itself.
    pub drawn: bool,
    pub file: bool,
    /// A button in a page with exactly one place for a file, which the page hides behind such a button.
    pub hides_file: bool,
    /// A real password field: the page shows dots. Not one for a code or a PIN.
    pub password: bool,
    pub disabled: bool,
    /// See `State`.
    pub format: Option<String>,
    pub group: Option<String>,
}

/// What a yes does in a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Click,
    Type { text: String, list: bool, submit: bool },
    /// Takes the line with this text from a list that the page draws itself; `typed` = it is a field
    /// where the text has to be typed first.
    Pick { text: String, typed: bool },
    /// On or off, whatever it was before.
    Check { on: bool },
    /// Gives a file to the page. `stamp` = the file as the user was asked about it.
    Send { file: PathBuf, stamp: String, hidden: bool },
    /// Puts in the password that the user keeps in the keyring. It is read only now, after the yes,
    /// and stands in no question, result or record.
    Password,
    /// The same with a secret value of the vault, which has this key (D104).
    Secret { key: String },
}

/// The only place for a file in a page.
const FILE_INPUT: &str = "input[type=file]";
/// Leaves the field that was just filled, as a person does: some forms save or check a value only then,
/// and the tool tells them only that something was typed. A fixed text: nothing of the page or the model is in it.
/// In a web component the real field is inside of it.
/// While our question window has the focus, the page would not hear that the field was left (D102).
/// Firefox adds a second `change` to that, which is held back: a form may save each one.
const LEAVE: &str = "(() => { let e = document.activeElement; while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement; if (e && /^(INPUT|TEXTAREA)$/.test(e.tagName)) { e.dispatchEvent(new Event('change', { bubbles: true })); let left = false; e.addEventListener('blur', () => { left = true; }, { once: true }); e.blur(); if (!left) { const once = (x) => x.stopImmediatePropagation(); addEventListener('change', once, true); e.dispatchEvent(new FocusEvent('blur')); e.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); removeEventListener('change', once, true); } } })()";

/// Reads the state of all fields. A fixed text too.
const STATE: &str = include_str!("state.js");

/// Folder in the profile for copies of files that a page gets.
const SENT: &str = "sent";

struct Live {
    pid: i32,
    ended: Arc<AtomicBool>,
    port: u16,
}

pub struct Browser {
    program: PathBuf,
    firefox: Vec<String>,
    search: String,
    own: Vec<String>,
    /// Prints the saved password.
    password: Vec<String>,
    pub vault: Option<std::sync::Arc<crate::vault::Vault>>,
    /// Our data folder of the browser, with the profile in it.
    home: PathBuf,
    sockets: PathBuf,
    live: Option<Live>,
    /// The last known addresses of the tabs, for the window.
    names: HashMap<String, String>,
    /// The second browser (D93): empty at each start, so no site can know the user by a login. Claude
    /// reads there what a search found.
    fresh: bool,
    /// Something of the user may be in it now: a text was typed, or a tab is not where we left it,
    /// so the user may have signed in there by hand. Stays until it ends.
    touched: bool,
    /// Where we left each tab.
    left: HashMap<String, String>,
    /// The heading of the page that was looked at last; empty = it has none.
    head: std::cell::RefCell<Option<String>>,
}

impl Browser {
    /// `None` when the settings have no browser.
    pub fn new(c: &Config) -> Option<Result<Browser, String>> {
        let program = tilde(c.browser.as_ref()?);
        if !program.is_file() {
            return Some(Err(format!("File not found: {}", program.display())));
        }
        let sockets = xdg("XDG_RUNTIME_DIR", ".cache").join("browser");
        Some(Ok(Browser { program, firefox: c.firefox.clone(), search: c.search.clone(), own: c.own_browser.clone(), password: keyring(), vault: None, home: xdg("XDG_DATA_HOME", ".local/share").join("browser"), sockets, live: None, names: HashMap::new(), fresh: false, touched: false, left: HashMap::new(), head: Default::default() }))
    }

    /// The second one beside it, which starts empty each time.
    pub fn second(&self) -> Browser {
        let beside = |p: &PathBuf| p.with_file_name(format!("{}-empty", p.file_name().unwrap_or_default().to_string_lossy()));
        let mut b = Browser { program: self.program.clone(), firefox: self.firefox.clone(), search: self.search.clone(), own: self.own.clone(), password: self.password.clone(), vault: self.vault.clone(), home: beside(&self.home), sockets: beside(&self.sockets), live: None, names: HashMap::new(), fresh: true, touched: false, left: HashMap::new(), head: Default::default() };
        // Left there when the service was killed.
        let _ = b.empty();
        b
    }

    /// The heading of the page that was looked at since the last time.
    pub fn head(&self) -> Option<String> {
        self.head.take()
    }

    /// Does this tab belong to it?
    pub fn has(&self, target: &str) -> bool {
        self.names.contains_key(target)
    }

    /// Nothing in it can come from a login or from what somebody typed.
    pub fn untouched(&self) -> bool {
        self.fresh && !self.touched
    }

    /// Is every tab where we left it? Else the user was here, or a page went on by itself.
    fn watch(&mut self, l: &[Tab]) {
        if self.fresh && l.iter().any(|t| is_page(&t.url) && self.left.get(&t.target) != Some(&place(&t.url))) {
            self.touched = true;
        }
    }

    fn leave(&mut self, l: &[Tab]) {
        self.left = l.iter().map(|t| (t.target.clone(), place(&t.url))).collect();
    }

    #[cfg(test)]
    pub fn for_tests(program: PathBuf, firefox: PathBuf, folder: &std::path::Path) -> Browser {
        Browser { program, firefox: vec![firefox.to_string_lossy().into_owned()], search: "https://find.example/?q=".into(), own: vec![folder.join("own").to_string_lossy().into_owned()], password: vec![folder.join("secret").to_string_lossy().into_owned()], vault: None, home: folder.join("browser"), sockets: folder.join("s"), live: None, names: HashMap::new(), fresh: false, touched: false, left: HashMap::new(), head: Default::default() }
    }

    /// As when the user closes the window.
    #[cfg(test)]
    pub fn kill_for_tests(&mut self) {
        let Some(l) = &self.live else { return };
        // SAFETY: plain integers.
        unsafe { libc::kill(l.pid, libc::SIGKILL) };
        while self.running() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn running(&self) -> bool {
        self.live.as_ref().is_some_and(|l| !l.ended.load(Ordering::Relaxed))
    }

    pub fn name_of(&self, target: &str) -> Option<&String> {
        self.names.get(target)
    }

    /// Starts Firefox, if its window is not there.
    fn start(&mut self, cancel: &AtomicBool) -> Result<(), Fail> {
        if self.running() {
            return Ok(());
        }
        let say = |e: std::io::Error| Fail::Tool(format!("start: {e}"));
        // The user closed the window: the tool still holds on to the old one.
        self.stop();
        self.empty().map_err(say)?;
        let profile = self.home.join("profile");
        for d in [&profile, &self.sockets] {
            DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(say)?;
        }
        let place = profile.to_string_lossy().into_owned();
        // After a crash of the service the tool may still run and hold on to a Firefox that is gone (D102).
        if fs::read_dir(&self.sockets).is_ok_and(|mut d| d.next().is_some()) {
            let _ = self.tool(&["close"], CLOSE_LIMIT, &AtomicBool::new(false));
        }
        fs::write(profile.join("user.js"), PREFS.replace("{profile}", &place)).map_err(say)?;
        fs::write(profile.join("net.pac"), PAC).map_err(say)?;
        // Copies of files that were given to pages of the last time.
        match fs::remove_dir_all(profile.join(SENT)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(say(e)),
            _ => {}
        }
        let sign = profile.join("WebDriverBiDiServer.json");
        let _ = fs::remove_file(&sign);
        let state = xdg("XDG_STATE_HOME", ".local/state");
        fs::create_dir_all(&state).map_err(say)?;
        let log = File::create(state.join(if self.fresh { "firefox-empty.log" } else { "firefox.log" })).map_err(say)?;
        let Some((first, rest)) = self.firefox.split_first() else { return Err(Fail::Tool("the setting `firefox` is empty".into())) };
        let mut cmd = Command::new(tilde(first));
        cmd.args(rest.iter().map(|a| a.replace("{profile}", &place)));
        cmd.args(["--no-remote", "--profile", &place, "--remote-debugging-port", "0", "about:blank"]);
        cmd.stdin(Stdio::null()).stderr(log.try_clone().map_err(say)?).stdout(log);
        // `--die-with-parent` means the thread that starts it, so that one stays until the end.
        let (out, got) = channel();
        let ended = Arc::new(AtomicBool::new(false));
        let over = ended.clone();
        std::thread::spawn(move || {
            match cmd.spawn() {
                Ok(mut c) => {
                    let _ = out.send(Ok(c.id() as i32));
                    let _ = c.wait();
                }
                Err(e) => {
                    let _ = out.send(Err(e));
                }
            }
            over.store(true, Ordering::Relaxed);
        });
        let pid = got.recv().map_err(|e| Fail::Tool(e.to_string()))?.map_err(say)?;
        self.live = Some(Live { pid, ended, port: 0 });
        let t = Instant::now();
        loop {
            // It may be half written.
            let port = fs::read_to_string(&sign).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v["ws_port"].as_u64());
            if let (Some(p), Some(l)) = (port, &mut self.live) {
                l.port = p as u16;
                return Ok(());
            }
            let why = match () {
                () if cancel.load(Ordering::Relaxed) => Fail::Cancelled,
                () if !self.running() => Fail::Tool("Firefox ended at the start; see firefox.log".into()),
                () if t.elapsed() > LIMIT => Fail::Late,
                () => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            };
            self.stop();
            return Err(why);
        }
    }

    /// The tool, connected to our Firefox.
    fn command(&self) -> Command {
        let port = self.live.as_ref().map_or(0, |l| l.port);
        let mut cmd = Command::new(&self.program);
        // Our own HOME, so that no settings of the user for this tool count.
        cmd.current_dir(&self.home).env_clear().env("PATH", "/usr/bin").env("HOME", &self.home).env("LC_ALL", "C.UTF-8");
        cmd.env("AGENT_BROWSER_SOCKET_DIR", &self.sockets).env("AGENT_BROWSER_SESSION", "agentos").env("AGENT_BROWSER_JSON", "true");
        // With an address it never starts or looks for a browser itself.
        cmd.env("AGENT_BROWSER_CDP", format!("ws://127.0.0.1:{port}")).env("AGENT_BROWSER_DEFAULT_TIMEOUT", PAGE_LIMIT_MS).env("AGENT_BROWSER_IDLE_TIMEOUT_MS", "0");
        cmd
    }

    /// Runs one command of the tool and returns its `data`.
    fn tool(&self, args: &[&str], limit: Duration, cancel: &AtomicBool) -> Result<Value, Fail> {
        let mut cmd = self.command();
        cmd.args(args);
        let text = run(&mut cmd, &[], MAX_MEMORY, limit, cancel)
            .map_err(|e| match e {
                Broken::Late => Fail::Late,
                Broken::Cancelled => Fail::Cancelled,
                Broken::TooMuch => Fail::Tool("the page is too large".into()),
                Broken::Failed(e) => Fail::Tool(format!("{}: {e}", self.program.display())),
            })?
            .1;
        let mut v: Value = serde_json::from_slice(&text).map_err(|e| Fail::Tool(format!("no readable answer: {e}")))?;
        if v["success"].as_bool() == Some(true) {
            if args.first() == Some(&"snapshot") {
                self.head.replace(Some(headings(&v["data"]).into_iter().next().unwrap_or_default()));
            }
            return Ok(v["data"].take());
        }
        let e = v["error"].as_str().unwrap_or("no reason given").to_string();
        Err(match e.to_lowercase() {
            _ if e.contains(REFUSED) => Fail::Private,
            l if l.contains("timeout") || l.contains("timed out") => Fail::Late,
            _ => Fail::Tool(e),
        })
    }

    fn all_tabs(&mut self, cancel: &AtomicBool) -> Result<Vec<Tab>, Fail> {
        let v = self.tool(&["tab", "list"], LIMIT, cancel)?;
        let s = |t: &Value, k: &str| t[k].as_str().unwrap_or("").to_string();
        let l: Vec<Tab> = v["tabs"].as_array().into_iter().flatten().map(|t| Tab { id: s(t, "tabId"), target: s(t, "targetId"), title: s(t, "title"), url: s(t, "url"), current: t["active"].as_bool() == Some(true) }).collect();
        self.names = l.iter().map(|t| (t.target.clone(), t.url.clone())).collect();
        Ok(l)
    }

    /// The open web pages. Pages of Firefox itself are left out, as the empty one it keeps ready.
    pub fn tabs(&mut self, cancel: &AtomicBool) -> Result<Vec<Tab>, Fail> {
        if !self.running() {
            return Ok(vec![]);
        }
        let mut l = self.all_tabs(cancel)?;
        l.retain(|t| is_page(&t.url));
        Ok(l)
    }

    /// Opens a page in a new tab and waits until it is there.
    pub fn open(&mut self, url: &str, cancel: &AtomicBool) -> Result<Page, Fail> {
        self.start(cancel)?;
        // The empty tab of a new window is used up first.
        let before = self.all_tabs(cancel)?;
        self.watch(&before);
        let empty = before.iter().any(|t| t.current && t.url == "about:blank");
        self.tool(&["network", "requests", "--clear"], LIMIT, cancel)?;
        let r = if empty { self.tool(&["open", "--", url], LIMIT, cancel) } else { self.tool(&["tab", "new", "--", url], LIMIT, cancel) };
        if let Err(e) = r {
            if let Ok(now) = self.all_tabs(cancel) {
                self.leave(&now);
            }
            // A page that is only slow stays; the tab of an error goes.
            if matches!(e, Fail::Private | Fail::Tool(_)) {
                let never = AtomicBool::new(false);
                let _ = if empty { self.tool(&["open", "about:blank"], LIMIT, &never) } else { self.tool(&["tab", "close"], LIMIT, &never) };
            }
            return Err(e);
        }
        let now = self.all_tabs(cancel)?;
        self.leave(&now);
        let tab = now.into_iter().find(|t| t.current).ok_or(Fail::NoTab)?;
        let v = self.tool(&["network", "requests", "--type", "document"], LIMIT, cancel)?;
        let bare = |u: &str| u.split('#').next().unwrap_or(u).to_string();
        let status = v["requests"].as_array().into_iter().flatten().rfind(|q| q["url"].as_str().is_some_and(|u| bare(u) == bare(&tab.url))).and_then(|q| q["status"].as_u64());
        Ok(Page { tab, status })
    }

    /// The site that gets the words of a search.
    pub fn search_host(&self) -> String {
        address(&self.search).map(|a| a.host).unwrap_or_default()
    }

    /// Searches the web on a search page. It stays open only when no results were found on it.
    pub fn find(&mut self, words: &str, cancel: &AtomicBool) -> Result<(Page, Vec<Hit>), Fail> {
        let page = self.open(&format!("{}{}", self.search, in_address(words)), cancel)?;
        let t = Instant::now();
        loop {
            // The page makes its list itself, a moment after it is there.
            let v = self.tool(&["eval", RESULTS], LIMIT, cancel)?;
            if v["result"] == "person" {
                // Not ours to solve or to get around.
                let _ = self.close_tab(&page.tab.target, cancel);
                return Err(Fail::Person(page.tab.url));
            }
            let list: Vec<Value> = v["result"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
            let s = |r: &Value, k: &str| r[k].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            let hits: Vec<Hit> = list.iter().filter_map(|r| address(r["url"].as_str()?).ok().filter(|a| !a.private()).map(|a| Hit { title: s(r, "title"), url: a.text, snippet: s(r, "snippet") })).collect();
            if !hits.is_empty() {
                // Each open page costs memory, and nobody needs this one any more.
                let _ = self.close_tab(&page.tab.target, cancel);
                return Ok((page, hits));
            }
            if page.status.is_some_and(|s| s >= 400) || t.elapsed() > FIND_WAIT {
                return Ok((page, hits));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    /// Hands an address to the user's own browser, which we neither see nor run.
    pub fn hand_over(&self, url: &str, cancel: &AtomicBool) -> Result<(), Fail> {
        let Some((first, rest)) = self.own.split_first() else { return Err(Fail::Tool("the setting `own_browser` is empty".into())) };
        let (code, out) = run(Command::new(tilde(first)).args(rest).arg(url), &[], MAX_MEMORY, LIMIT, cancel).map_err(|e| Fail::Tool(format!("{first}: {e:?}")))?;
        if code == 0 { Ok(()) } else { Err(Fail::Tool(format!("{first} ended with {code}: {}", String::from_utf8_lossy(&out)))) }
    }

    /// Makes a tab the current one; also the one that is seen.
    pub fn focus(&mut self, target: &str, cancel: &AtomicBool) -> Result<Tab, Fail> {
        let t = self.tabs(cancel)?.into_iter().find(|t| t.target == target).ok_or(Fail::NoTab)?;
        self.tool(&["tab", &t.id], LIMIT, cancel)?;
        Ok(t)
    }

    /// Does `f` in a tab, and then shows the tab again that the user saw before.
    fn within<T>(&mut self, target: &str, cancel: &AtomicBool, f: impl FnOnce(&Browser) -> Result<T, Fail>) -> Result<(Tab, T), Fail> {
        let l = self.tabs(cancel)?;
        self.watch(&l);
        let t = l.iter().find(|t| t.target == target).ok_or(Fail::NoTab)?.clone();
        let before = l.into_iter().find(|b| b.current && !t.current).filter(|_| {
            // The user may have gone to another one by hand; then there is no way to tell which.
            self.tool(&["eval", "document.visibilityState"], LIMIT, cancel).is_ok_and(|v| v["result"] == "visible")
        });
        if !t.current {
            self.tool(&["tab", &t.id], LIMIT, cancel)?;
        }
        let r = f(self);
        if let Some(b) = before {
            let _ = self.tool(&["tab", &b.id], LIMIT, &AtomicBool::new(false));
        }
        Ok((t, r?))
    }

    /// What a person can read on a page. Not from `read`: that also gives hidden text.
    pub fn text(&mut self, target: &str, cancel: &AtomicBool) -> Result<(Tab, String), Fail> {
        self.within(target, cancel, |b| {
            let t = Instant::now();
            loop {
                let text = plain_text(b.tool(&["snapshot"], LIMIT, cancel)?["snapshot"].as_str().unwrap_or(""));
                if !text.is_empty() || t.elapsed() > TEXT_WAIT {
                    return Ok(text);
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        })
    }

    /// The links, buttons and fields whose label has `find`: how many there are, and `n` of them
    /// after the first `skip`. A link or button without a label says nothing, and some forms are full of them.
    pub fn elements(&mut self, target: &str, find: &str, skip: usize, n: usize, cancel: &AtomicBool) -> Result<(Tab, usize, Vec<Element>), Fail> {
        let (tab, (total, es)) = self.within(target, cancel, |b| {
            let v = b.tool(&["snapshot", "-i"], LIMIT, cancel)?;
            let l: Vec<Part> = parts(&v).into_iter().filter(|p| p.label.to_lowercase().contains(find)).filter(|p| !p.label.trim().is_empty() || matches!(p.role, "field" | "checkbox")).collect();
            let total = l.len();
            let l: Vec<Part> = l.into_iter().skip(skip).take(n).collect();
            let states = b.states(&l, cancel)?;
            let mut out = Vec::new();
            for (p, state) in l.into_iter().zip(states) {
                out.push(Element { role: b.kind(&p.id, p.role, &p.label, cancel)?, place: p.place, label: p.label, state });
            }
            Ok((total, out))
        })?;
        Ok((tab, total, es))
    }

    /// Several commands of the tool in one call; `None` for one that did not work.
    fn batch(&self, l: &[Vec<&str>], cancel: &AtomicBool) -> Result<Vec<Option<Value>>, Fail> {
        let out = match run(self.command().args(["batch", "--omit-command"]), serde_json::json!(l).to_string().as_bytes(), MAX_MEMORY, LIMIT, cancel) {
            Ok((_, out)) => out,
            Err(Broken::Late) => return Err(Fail::Late),
            Err(Broken::Cancelled) => return Err(Fail::Cancelled),
            Err(e) => return Err(Fail::Tool(format!("{e:?}"))),
        };
        let v: Vec<Value> = serde_json::from_slice(&out).unwrap_or_default();
        Ok((0..l.len()).map(|i| v.get(i).filter(|x| x["success"] == true).map(|x| x["result"].clone())).collect())
    }

    /// How these elements are now. The tool says what is required, checked and disabled; the rest comes
    /// from a script, whose fields are found by their place on the screen.
    fn states(&self, l: &[Part], cancel: &AtomicBool) -> Result<Vec<State>, Fail> {
        let ids: Vec<String> = l.iter().map(|p| format!("@{}", p.id)).collect();
        let mut ask: Vec<Vec<&str>> = ids.iter().map(|id| vec!["get", "box", id]).collect();
        ask.push(vec!["eval", STATE]);
        let got = self.batch(&ask, cancel)?;
        let fields: Vec<Value> = got.last().and_then(|v| v.as_ref()).and_then(|v| v["result"].as_str()).and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        let near = |f: &&Value, b: &Value| ["x", "y", "width", "height"].iter().enumerate().all(|(i, k)| f["box"][i].as_f64().zip(b[*k].as_f64()).is_some_and(|(p, q)| (p - q).abs() < 1.0));
        Ok(l.iter()
            .zip(got)
            .map(|(p, at)| {
                let has = |f: &str| p.flags.iter().any(|x| x == f);
                let mut s = State { required: has("required"), disabled: has("disabled"), checked: (p.role == "checkbox").then(|| has("checked") || has("checked=true")), ..State::default() };
                let same: Vec<&Value> = at.iter().flat_map(|b| fields.iter().filter(|f| near(f, b)).collect::<Vec<_>>()).collect();
                // Two at the same place: there is no way to tell which.
                if let [f] = same[..] {
                    let text = |k: &str| f[k].as_str().map(str::to_string);
                    s.checked = f["checked"].as_bool().or(s.checked);
                    (s.empty, s.untaken, s.error, s.format, s.group, s.value) = (f["empty"].as_bool(), f["untaken"] == true, text("error"), text("format"), text("group"), text("value"));
                }
                s
            })
            .collect())
    }

    /// The page as a whole, without the finer kinds of its elements.
    pub fn outline(&mut self, target: &str, cancel: &AtomicBool) -> Result<Outline, Fail> {
        let (tab, (headings, items)) = self.within(target, cancel, |b| {
            let v = b.tool(&["snapshot", "-i"], LIMIT, cancel)?;
            let headings = headings(&v);
            let l = parts(&v);
            let states = b.states(&l, cancel)?;
            Ok((headings, l.into_iter().zip(states).map(|(p, state)| Item { role: p.role, list: p.tool_role == "combobox", label: p.label, state }).collect()))
        })?;
        Ok(Outline { url: tab.url, headings, items })
    }

    /// The fields that can keep a form from going on.
    pub fn open_points(&mut self, target: &str, cancel: &AtomicBool) -> Result<Vec<Element>, Fail> {
        let l = self.elements(target, "", 0, MAX_POINTS, cancel)?.2;
        Ok(l.into_iter().filter(|e| ["field", "checkbox", "password", "card"].contains(&e.role) && e.state.problem().is_some()).collect())
    }

    /// Did the page take all of this? One answer for each: what is wrong, and how the element is now.
    pub fn check(&mut self, target: &str, l: &[(Spot, Act)], cancel: &AtomicBool) -> Result<Vec<Option<(&'static str, State)>>, Fail> {
        let r = self.within(target, cancel, |b| {
            let v = b.tool(&["snapshot", "-i"], LIMIT, cancel)?;
            let mut found = Vec::new();
            for (s, a) in l {
                found.push(match (b.same(&v, s, cancel), a) {
                    (Ok(p), _) => Some(p),
                    // A button that opens a list has the chosen line as its label then.
                    (Err(Fail::Changed), Act::Pick { text, .. }) => parts(&v).into_iter().find(|p| p.role == "button" && plain(&p.label).contains(&plain(text)) && p.tool_role != "option"),
                    (Err(Fail::Changed), _) => None,
                    (Err(e), _) => return Err(e),
                });
            }
            let there: Vec<Part> = found.iter().flatten().cloned().collect();
            let mut states = b.states(&there, cancel)?.into_iter();
            Ok(found.iter().zip(l).map(|(p, (_, a))| {
                let s = p.as_ref().and_then(|_| states.next()).unwrap_or_default();
                // Compared here, so that a field which cuts it off is seen; the value goes nowhere.
                let secret = if let Act::Secret { key } = a { b.vault.as_ref().and_then(|v| v.get(key)).map(|e| Act::Type { text: e.value, list: false, submit: false }) } else { None };
                s.wrong(secret.as_ref().unwrap_or(a)).map(|w| (w, s))
            }).collect())
        })?;
        Ok(r.1)
    }

    /// The finer kind of a field, button or link, from the element itself.
    fn kind(&self, id: &str, role: &'static str, label: &str, cancel: &AtomicBool) -> Result<&'static str, Fail> {
        let get = |name: &str| self.attr(id, name, cancel).map(|v| v.map(|v| v.to_lowercase()));
        if role == "field" {
            let (kind, auto) = (get("type")?.unwrap_or_default(), get("autocomplete")?.unwrap_or_default());
            let mut words = vec![label.to_lowercase()];
            for a in ["name", "id", "placeholder", "aria-label"] {
                words.extend(get(a)?);
            }
            return Ok(secret_field(&kind, &auto, &words).unwrap_or(role));
        }
        Ok(match role {
            "button" if get("type")?.as_deref() == Some("submit") => "submit",
            "button" if get("type")?.as_deref() == Some("file") => "file",
            "link" if get("download")?.is_some() => "download",
            r => r,
        })
    }

    fn attr(&self, id: &str, name: &str, cancel: &AtomicBool) -> Result<Option<String>, Fail> {
        Ok(self.tool(&["get", "attr", &format!("@{id}"), name], LIMIT, cancel)?["value"].as_str().map(str::to_string))
    }

    /// The element that the model saw, in what the tool says of the page now.
    fn same(&self, v: &Value, s: &Spot, cancel: &AtomicBool) -> Result<Part, Fail> {
        for p in parts(v) {
            if p.label == s.label && p.place == s.place && self.kind(&p.id, p.role, &p.label, cancel)? == s.role {
                return Ok(p);
            }
        }
        Err(Fail::Changed)
    }

    /// Is the element still the one that the model saw? Then what it really is.
    pub fn look(&mut self, s: &Spot, cancel: &AtomicBool) -> Result<Aim, Fail> {
        let (tab, mut aim) = self.within(&s.target, cancel, |b| {
            let v = b.tool(&["snapshot", "-i"], LIMIT, cancel)?;
            let p = b.same(&v, s, cancel)?;
            let text = b.tool(&["get", "text", &format!("@{}", p.id)], LIMIT, cancel)?;
            let kind = b.attr(&p.id, "type", cancel)?.map(|t| t.to_lowercase());
            // A real list has none of these; a field that only looks like one has.
            let mut drawn = false;
            if p.tool_role == "combobox" {
                drawn = kind.is_some();
                for a in ["role", "list", "aria-autocomplete"] {
                    drawn = drawn || b.attr(&p.id, a, cancel)?.is_some();
                }
            } else if s.role == "field" && p.tool_role == "textbox" {
                // A text field with a list of its own: only a line chosen from it counts for the page.
                drawn = b.attr(&p.id, "aria-haspopup", cancel)?.as_deref() == Some("listbox") || b.attr(&p.id, "aria-autocomplete", cancel)?.is_some_and(|a| a == "list" || a == "both");
            } else if s.role == "button" {
                drawn = b.attr(&p.id, "aria-haspopup", cancel)?.as_deref() == Some("listbox");
            }
            let file = kind.as_deref() == Some("file");
            let state = b.states(std::slice::from_ref(&p), cancel)?.remove(0);
            let hides_file = s.role == "button" && !file && !drawn && b.tool(&["get", "count", FILE_INPUT], LIMIT, cancel)?["count"].as_u64() == Some(1);
            Ok(Aim {
                title: String::new(),
                text: if s.role == "field" { String::new() } else { text["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ") },
                leads_to: b.attr(&p.id, "href", cancel)?,
                framed: in_frame(v["snapshot"].as_str().unwrap_or(""), &p.id),
                list: p.tool_role == "combobox" && !drawn,
                drawn,
                file,
                hides_file,
                password: kind.as_deref() == Some("password") && !b.attr(&p.id, "autocomplete", cancel)?.is_some_and(|a| a.to_lowercase().contains("one-time")),
                disabled: state.disabled,
                format: state.format,
                group: state.group,
            })
        })?;
        if tab.url != s.url {
            return Err(Fail::Changed);
        }
        aim.title = tab.title;
        Ok(aim)
    }

    /// Clicks or types, and returns a new tab that came of it, else the same one; `None` when that is
    /// gone. Another tab that the user went to meanwhile is not told.
    pub fn act(&mut self, s: &Spot, a: &Act, cancel: &AtomicBool) -> Result<Option<(Tab, bool)>, Fail> {
        let l = self.tabs(cancel)?;
        self.watch(&l);
        let before: Vec<String> = l.iter().map(|t| t.target.clone()).collect();
        let t = l.into_iter().find(|t| t.target == s.target).ok_or(Fail::NoTab)?;
        if t.url != s.url {
            return Err(Fail::Changed);
        }
        if !t.current {
            self.tool(&["tab", &t.id], LIMIT, cancel)?;
        }
        // Some fields open only a moment after the one before them was filled.
        let start = Instant::now();
        let at = loop {
            let p = self.same(&self.tool(&["snapshot", "-i"], LIMIT, cancel)?, s, cancel)?;
            if !p.flags.iter().any(|f| f == "disabled") {
                break format!("@{}", p.id);
            }
            if start.elapsed() > TEXT_WAIT {
                return Err(Fail::Disabled);
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        self.touched |= !matches!(a, Act::Click);
        match a {
            Act::Click => self.tool(&["click", &at], LIMIT, cancel)?,
            Act::Check { on } => self.tool(&[if *on { "check" } else { "uncheck" }, &at], LIMIT, cancel)?,
            Act::Password => {
                self.put_password(&at, cancel)?;
                Value::Null
            }
            Act::Secret { key } => {
                let v = self.vault.as_ref().and_then(|v| v.get(key)).filter(|e| e.secret).ok_or(Fail::NoSecret)?;
                self.put_in(&at, &v.value, cancel)?;
                Value::Null
            }
            Act::Send { file, stamp, hidden } => {
                let copy = self.copy_in(file, stamp)?;
                self.tool(&["upload", if *hidden { FILE_INPUT } else { &at }, &copy.to_string_lossy()], LIMIT, cancel)?
            }
            Act::Pick { text, typed } => {
                self.pick(s, text, *typed, cancel)?;
                Value::Null
            }
            Act::Type { text, list: true, .. } => match self.tool(&["select", &at, "--", text], LIMIT, cancel) {
                Err(Fail::Tool(e)) if e.contains("option_not_found") => {
                    // "no" is the line "No".
                    let l = self.lines_of(&at, cancel)?;
                    let same: Vec<_> = l.iter().filter(|x| plain(x) == plain(text)).collect();
                    let [one] = same[..] else { return Err(Fail::NoOption(l)) };
                    self.tool(&["select", &at, "--", one], LIMIT, cancel)?
                }
                r => r?,
            },
            Act::Type { text, .. } => self.tool(&["fill", &at, "--", text], LIMIT, cancel)?,
        };
        if matches!(a, Act::Type { submit: true, .. }) {
            self.tool(&["press", "Enter"], LIMIT, cancel)?;
        } else if matches!(a, Act::Type { list: false, .. } | Act::Password | Act::Secret { .. }) {
            self.tool(&["eval", LEAVE], LIMIT, cancel)?;
        }
        // A page that comes because of it needs a moment.
        self.tool(&["wait", "700"], LIMIT, cancel)?;
        let l = self.tabs(cancel)?;
        self.leave(&l);
        let new = l.iter().position(|t| t.current && !before.contains(&t.target));
        let i = new.or_else(|| l.iter().position(|t| t.target == s.target));
        Ok(i.map(|i| (l[i].clone(), new.is_some())))
    }

    /// From the keyring straight to the tool, over its input: a command line can be seen by other programs.
    /// Whatever goes wrong is said without the tool's own words.
    fn put_password(&self, at: &str, cancel: &AtomicBool) -> Result<(), Fail> {
        let Some((first, rest)) = self.password.split_first() else { return Err(Fail::NoPassword) };
        let secret = match run(Command::new(first).args(rest), &[], MAX_MEMORY, LIMIT, cancel) {
            Ok((0, out)) => String::from_utf8(out).map_err(|_| Fail::NoPassword)?,
            Err(Broken::Cancelled) => return Err(Fail::Cancelled),
            _ => return Err(Fail::NoPassword),
        };
        let secret = secret.trim_end_matches('\n');
        if secret.is_empty() {
            return Err(Fail::NoPassword);
        }
        self.put_in(at, secret, cancel)
    }

    fn put_in(&self, at: &str, secret: &str, cancel: &AtomicBool) -> Result<(), Fail> {
        let input = serde_json::json!([["fill", at, "--", secret]]).to_string();
        let ok = match run(self.command().args(["batch", "--bail", "--omit-command"]), input.as_bytes(), MAX_MEMORY, LIMIT, cancel) {
            Ok((code, _)) => code == 0,
            Err(Broken::Cancelled) => return Err(Fail::Cancelled),
            Err(_) => false,
        };
        if ok { Ok(()) } else { Err(Fail::Tool("the secret value could not be filled in".into())) }
    }

    /// Chooses a line of a list that the page draws itself, as a person does: with keys, because some
    /// lists open only then, and a text that is only typed is no choice for the page. When there is no
    /// such line, its lines are told, and the field is empty again.
    fn pick(&self, s: &Spot, text: &str, typed: bool, cancel: &AtomicBool) -> Result<(), Fail> {
        let r = self.pick_line(s, text, typed, cancel);
        if let Err(Fail::NoOption(_)) = &r {
            let at = self.field_of(s, cancel)?;
            if typed {
                self.tool(&["focus", &at], LIMIT, cancel)?;
                self.tool(&["press", "Control+a"], LIMIT, cancel)?;
                self.tool(&["press", "Backspace"], LIMIT, cancel)?;
                // The page may draw its list only a moment later, and it would then stay open for the next field.
                self.tool(&["wait", "900"], LIMIT, cancel)?;
                self.tool(&["eval", LEAVE], LIMIT, cancel)?;
                self.tool(&["wait", "300"], LIMIT, cancel)?;
            } else {
                self.tool(&["click", &at], LIMIT, cancel)?;
            }
        }
        r
    }

    /// The field of a list. An open list can hide all else of the page, so it is closed then.
    fn field_of(&self, s: &Spot, cancel: &AtomicBool) -> Result<String, Fail> {
        let find = || Ok(format!("@{}", self.same(&self.tool(&["snapshot", "-i"], LIMIT, cancel)?, s, cancel)?.id));
        match find() {
            Err(Fail::Changed) => {
                self.tool(&["press", "Escape"], LIMIT, cancel)?;
                find()
            }
            r => r,
        }
    }

    fn pick_line(&self, s: &Spot, text: &str, typed: bool, cancel: &AtomicBool) -> Result<(), Fail> {
        // Each look at the page numbers its elements anew, and an open list adds some.
        let field = || self.field_of(s, cancel);
        let keys = |t: &str| -> Result<(), Fail> {
            self.tool(&["focus", &field()?], LIMIT, cancel)?;
            self.tool(&["press", "Control+a"], LIMIT, cancel)?;
            self.tool(&["keyboard", "type", "--", t], LIMIT, cancel).map(|_| ())
        };
        if typed { keys(text)? } else { self.tool(&["click", &field()?], LIMIT, cancel).map(|_| ())? }
        let line = match self.option(text, cancel) {
            Err(Fail::NoOption(_)) if typed => {
                keys(&text.chars().take(1).collect::<String>())?;
                match self.option(text, cancel) {
                    // Not one line begins like that: an empty field shows all of them.
                    Err(Fail::NoOption(l)) if l.is_empty() => {
                        self.tool(&["press", "Backspace"], LIMIT, cancel)?;
                        self.option(text, cancel)?
                    }
                    r => r?,
                }
            }
            r => r?,
        };
        self.tool(&["click", &format!("@{line}")], LIMIT, cancel)?;
        if typed {
            self.tool(&["wait", "300"], LIMIT, cancel)?;
            let now = self.tool(&["get", "value", &field()?], LIMIT, cancel)?;
            if now["value"].as_str().is_some_and(|v| plain(v) != plain(text)) {
                return Err(Fail::NoOption(vec![]));
            }
        }
        Ok(())
    }

    /// The one line with this text in a list that the page draws itself. It may come a moment later.
    fn option(&self, text: &str, cancel: &AtomicBool) -> Result<String, Fail> {
        let t = Instant::now();
        loop {
            let v = self.tool(&["snapshot", "-i"], LIMIT, cancel)?;
            let mut l = Vec::new();
            for (id, r) in v["refs"].as_object().into_iter().flatten() {
                // The lines of a real list have no such attribute, and cannot be clicked.
                if r["role"] == "option" && plain(r["name"].as_str().unwrap_or("")) == plain(text) && self.attr(id, "role", cancel)?.is_some() {
                    l.push(id.clone());
                }
            }
            match l.len() {
                1 => return Ok(l.remove(0)),
                0 if t.elapsed() < TEXT_WAIT => std::thread::sleep(Duration::from_millis(300)),
                _ => {
                    let l = parts(&v).into_iter().filter(|p| p.tool_role == "option").map(|p| p.label).filter(|l| !l.trim().is_empty());
                    return Err(Fail::NoOption(l.collect()));
                }
            }
        }
    }

    /// The lines of a real list.
    fn lines_of(&self, at: &str, cancel: &AtomicBool) -> Result<Vec<String>, Fail> {
        let v = self.tool(&["snapshot", "-i"], LIMIT, cancel)?;
        let mark = format!("ref={}]", at.trim_start_matches('@'));
        let l: Vec<(usize, &str, String, &str)> = v["snapshot"].as_str().unwrap_or("").lines().filter_map(node).collect();
        let Some(i) = l.iter().position(|n| n.3.contains(&mark)) else { return Ok(vec![]) };
        Ok(l[i + 1..].iter().take_while(|n| n.0 > l[i].0).filter(|n| n.1 == "option" && !n.2.trim().is_empty()).map(|n| n.2.clone()).collect())
    }

    /// Firefox may see only its profile, so it gets a copy there: of exactly the file that the user
    /// was asked about. It stays until the next start, because a page may read it only when the form is sent.
    fn copy_in(&self, file: &std::path::Path, stamp: &str) -> Result<PathBuf, Fail> {
        let say = |e: std::io::Error| Fail::Tool(format!("copy: {e}"));
        let all = self.home.join("profile").join(SENT);
        DirBuilder::new().recursive(true).mode(0o700).create(&all).map_err(say)?;
        let folder = all.join(fs::read_dir(&all).map_err(say)?.count().to_string());
        DirBuilder::new().mode(0o700).create(&folder).map_err(say)?;
        let to = folder.join(file.file_name().ok_or(Fail::Changed)?);
        fs::copy(file, &to).map_err(say)?;
        if version(file) != stamp {
            let _ = fs::remove_dir_all(&folder);
            return Err(Fail::Changed);
        }
        Ok(to)
    }

    pub fn tab(&mut self, target: &str, cancel: &AtomicBool) -> Result<Tab, Fail> {
        self.tabs(cancel)?.into_iter().find(|t| t.target == target).ok_or(Fail::NoTab)
    }

    pub fn close_tab(&mut self, target: &str, cancel: &AtomicBool) -> Result<(), Fail> {
        let all = self.all_tabs(cancel)?;
        let t = all.iter().find(|t| t.target == target).ok_or(Fail::NoTab)?;
        // The last one cannot be closed without the window, so it becomes empty.
        if all.iter().filter(|t| t.url != "about:newtab").count() == 1 {
            self.tool(&["tab", &t.id], LIMIT, cancel)?;
            return self.tool(&["open", "about:blank"], LIMIT, cancel).map(|_| ());
        }
        self.tool(&["tab", "close", &t.id], LIMIT, cancel).map(|_| ())
    }

    /// Closes Firefox as its own menu does, so that logins and settings are saved.
    pub fn stop(&mut self) {
        if self.live.is_none() {
            return;
        }
        let _ = self.tool(&["close"], CLOSE_LIMIT, &AtomicBool::new(false));
        let Some(l) = self.live.take() else { return };
        if !l.ended.load(Ordering::Relaxed) {
            // It takes a moment until Firefox knows that the tool has let go of it.
            let t = Instant::now();
            while let Err(e) = say_close(l.port) {
                if t.elapsed() > CLOSE_LIMIT / 2 {
                    eprintln!("Firefox could not be asked to close: {e}");
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let t = Instant::now();
        while !l.ended.load(Ordering::Relaxed) {
            if t.elapsed() > CLOSE_LIMIT {
                // SAFETY: plain integers. The process has not been waited for, so the number is still its own.
                unsafe { libc::kill(l.pid, libc::SIGKILL) };
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.names.clear();
        if let Err(e) = self.empty() {
            eprintln!("the second browser was not emptied: {e}");
        }
    }

    /// Takes away all that the second browser kept.
    fn empty(&mut self) -> std::io::Result<()> {
        if !self.fresh {
            return Ok(());
        }
        (self.touched, self.left) = (false, HashMap::new());
        match fs::remove_dir_all(self.home.join("profile")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// To compare what stands on a page.
fn plain(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn is_page(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Site and path. Pages often change the rest of their address by themselves.
fn place(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/').to_string()
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The tool cannot close a Firefox that it did not start, so this says it in Firefox's own protocol.
fn say_close(port: u16) -> std::io::Result<()> {
    let mut s = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1))?;
    s.set_read_timeout(Some(Duration::from_secs(1)))?;
    let hello = format!("GET /session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: YWdlbnRvcy1icm93c2VyIQ==\r\nSec-WebSocket-Version: 13\r\n\r\n");
    s.write_all(hello.as_bytes())?;
    let mut answer = [0; 4096];
    // An answer comes in pieces: the first is often only the head of the frame.
    let mut hear = |s: &mut TcpStream, until: &str| {
        let mut said = String::new();
        while !said.contains(until) {
            match s.read(&mut answer)? {
                0 => return Err(std::io::Error::other("no answer")),
                n => said += &String::from_utf8_lossy(&answer[..n]),
            }
        }
        Ok(said)
    };
    hear(&mut s, "\r\n\r\n")?;
    for (id, m) in [("\"id\":1,", r#"{"id":1,"method":"session.new","params":{"capabilities":{}}}"#), ("\"id\":2,", r#"{"id":2,"method":"browser.close","params":{}}"#)] {
        // One short text frame. Firefox does not take a mask of zeros.
        let mask = [7, 11, 13, 17];
        let mut f = vec![0x81, 0x80 | m.len() as u8];
        f.extend(mask);
        f.extend(m.bytes().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        s.write_all(&f)?;
        let said = hear(&mut s, id)?;
        if !said.contains("\"type\":\"success\"") {
            return Err(std::io::Error::other(said.chars().take(200).collect::<String>()));
        }
    }
    Ok(())
}

/// Something to click or fill, from the tool's list. Not from its drawing of the page: what the
/// user typed into a field could pretend to be a button there.
#[derive(Clone)]
struct Part {
    id: String,
    /// What the tool says of it: `required`, `disabled`, `checked=false`.
    flags: Vec<String>,
    tool_role: String,
    role: &'static str,
    label: String,
    place: String,
}

fn parts(v: &Value) -> Vec<Part> {
    let tree = v["snapshot"].as_str().unwrap_or("");
    let mut l: Vec<(usize, Part)> = v["refs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, r)| {
            let tool_role = r["role"].as_str()?.to_string();
            let at = tree.find(&format!("ref={id}]"));
            // A line of a list that the page draws itself is clicked like a button. Those of a real list are not.
            let role = if tool_role == "option" { if in_real_list(tree, at?) { return None } else { "button" } } else { role(&tool_role)? };
            let flags = at.and_then(|at| node(tree[..at].rfind('\n').map_or(tree, |i| &tree[i + 1..]).lines().next()?)).and_then(|n| n.3.split_once('[').map(|x| x.1.split(']').next().unwrap_or("").split(", ").map(str::to_string).collect()));
            let p = Part { id: id.clone(), flags: flags.unwrap_or_default(), role, tool_role, label: r["name"].as_str().unwrap_or("").to_string(), place: String::new() };
            Some((at.unwrap_or(usize::MAX), p))
        })
        .collect();
    l.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
    let mut l: Vec<Part> = l.into_iter().map(|x| x.1).collect();
    let mut count: HashMap<(&'static str, String), usize> = HashMap::new();
    let nth: Vec<usize> = l
        .iter()
        .map(|p| {
            let n = count.entry((p.role, p.label.clone())).or_default();
            *n += 1;
            *n
        })
        .collect();
    for (p, n) in l.iter_mut().zip(nth) {
        p.place = format!("{n}/{}", count[&(p.role, p.label.clone())]);
    }
    l
}

/// Is the line of the tree at this place directly below a combobox?
fn in_real_list(tree: &str, at: usize) -> bool {
    let depth = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let start = tree[..at].rfind('\n').map_or(0, |i| i + 1);
    let mine = depth(&tree[start..]);
    tree[..start].lines().rev().find(|l| depth(l) < mine).and_then(node).is_some_and(|n| n.1 == "combobox")
}

/// The roles of 06; `None` = nothing to click or fill.
fn role(r: &str) -> Option<&'static str> {
    Some(match r {
        "link" => "link",
        "button" | "menuitem" | "tab" | "generic" => "button",
        "textbox" | "searchbox" | "combobox" | "spinbutton" | "slider" => "field",
        "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio" => "checkbox",
        _ => return None,
    })
}

/// A number that a person is known by. Its field says only whether it is filled.
pub fn id_number(label: &str) -> bool {
    let l = label.to_lowercase();
    ["passport", "social security", "national id", "identity", "id number", "id card", "tax id", "tax number", "aadhaar", "aadhar", "pan number", "pan card", "driving licen", "driver's licen", "driver licen", "ausweis", "steuer"].iter().any(|x| l.contains(x)) || l.split(|c: char| !c.is_alphanumeric()).any(|w| ["ssn", "pan", "nino", "tin"].contains(&w))
}

/// A field that only the user may fill in, from the field itself: its type, what it asks the browser to
/// fill in, and its names.
pub fn secret_field(kind: &str, auto: &str, words: &[String]) -> Option<&'static str> {
    if kind == "password" || auto.contains("password") || auto.contains("one-time-code") {
        return Some("password");
    }
    if auto.contains("cc-") {
        return Some("card");
    }
    let has = |l: &[&str]| words.iter().any(|w| l.iter().any(|x| w.contains(x)));
    // Short ones only as words of their own: `pin` is also in `shipping`.
    let is = |l: &[&str]| words.iter().any(|w| w.split(|c: char| !c.is_alphanumeric()).any(|p| l.contains(&p)));
    if has(&["password", "passwd", "passphrase", "passwort", "kennwort", "mot de passe", "contraseña", "senha", "wachtwoord", "security code", "verification code", "one-time", "secret"]) || is(&["pwd", "pass", "pin", "otp", "totp", "2fa", "mfa", "tan"]) {
        return Some("password");
    }
    if has(&["card number", "cardnumber", "card-number", "card_number", "cardnum", "ccnum", "credit card", "creditcard", "debit card", "kartennummer", "card no", "expiry date", "name on card"]) || is(&["cvc", "cvv", "cvv2", "csc", "iban", "cc"]) {
        return Some("card");
    }
    None
}

/// Does the element stand below a frame in the tree?
fn in_frame(tree: &str, id: &str) -> bool {
    let mark = format!("ref={id}]");
    let lines: Vec<(usize, &str, &str)> = tree.lines().filter_map(|l| node(l).map(|(d, r, _, _)| (d, r, l))).collect();
    let Some(i) = lines.iter().position(|l| l.2.contains(&mark)) else { return true };
    let mut depth = lines[i].0;
    for (d, r, _) in lines[..i].iter().rev() {
        if *d < depth {
            depth = *d;
            if r.eq_ignore_ascii_case("iframe") {
                return true;
            }
        }
    }
    false
}

// ---------- the text of a page ----------

/// One line of the tool's tree: depth, role, name, and the rest (`[level=2, ref=e1]`, `: value`).
fn node(line: &str) -> Option<(usize, &str, String, &str)> {
    let l = line.trim_start_matches(' ');
    let (depth, l) = ((line.len() - l.len()) / 2, l.strip_prefix("- ")?);
    let end = l.find([' ', ':']).unwrap_or(l.len());
    let (role, rest) = (&l[..end], &l[end..]);
    let Some(q) = rest.strip_prefix(" \"") else { return Some((depth, role, String::new(), rest)) };
    let mut skip = false;
    let close = q.char_indices().find(|(_, c)| {
        let end = !skip && *c == '"';
        skip = !skip && *c == '\\';
        end
    })?;
    let name = serde_json::from_str(&rest[1..close.0 + 3]).unwrap_or_else(|_| q[..close.0].to_string());
    Some((depth, role, name, &q[close.0 + 1..]))
}

/// Puts a piece of text behind another. A page often parts them only by their looks, so that a price
/// and what follows ran together: "₹699" and "79% off" became "₹69979% off". Halves of a word, as
/// after a large first letter, and "5" with "th" stay together.
fn add(line: &mut String, piece: &str) {
    if let (Some(a), Some(b)) = (line.chars().last(), piece.chars().next()) {
        let sign = |c: char| "₹$€£¥".contains(c);
        let word = a.is_lowercase() || a.is_numeric() || a == '%';
        let apart = match b {
            _ if a.is_whitespace() || "([{".contains(a) => false,
            _ if sign(b) => true,
            _ if b.is_uppercase() => word || ").!?".contains(a),
            _ => b.is_numeric() && word,
        };
        if apart {
            line.push(' ');
        }
    }
    *line += piece;
}

/// The name of a link or button, with its pieces apart when it is made of them.
fn name_of_pieces(name: &str, below: &[&str], depth: usize) -> String {
    let mut out = String::new();
    for (_, role, n, _) in below.iter().map_while(|l| node(l).filter(|x| x.0 > depth)) {
        if role == "StaticText" {
            add(&mut out, &n);
        }
    }
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    // Else the page gives it a name of its own.
    if bare(&out) == bare(name) { out } else { name.to_string() }
}

/// The tree as text to read. What stands in fields is left out: it may be a card number.
fn plain_text(tree: &str) -> String {
    let (mut out, mut line) = (Vec::<String>::new(), String::new());
    let mut flush = |line: &mut String| {
        let t = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            out.push(t);
        }
        line.clear();
    };
    // Below a node whose name already says it all.
    let mut under: Option<usize> = None;
    // The last part of the page that has lines of its own.
    let mut block: Option<usize> = None;
    let all: Vec<&str> = tree.lines().collect();
    for (i, l) in all.iter().enumerate() {
        let Some((depth, role, mut name, rest)) = node(l) else { continue };
        if under.is_some_and(|u| depth > u) {
            continue;
        }
        under = None;
        if block.is_some_and(|b| depth <= b) {
            flush(&mut line);
            block = None;
        }
        let whole = !name.is_empty() && ["heading", "link", "button", "cell", "columnheader", "rowheader", "gridcell", "option", "image", "tab", "menuitem"].contains(&role);
        if whole {
            under = Some(depth);
            name = name_of_pieces(&name, &all[i + 1..], depth);
        }
        match role {
            "StaticText" => add(&mut line, &name),
            "ListMarker" => {
                flush(&mut line);
                line += &name;
            }
            "link" => add(&mut line, &name),
            "button" | "tab" | "menuitem" => line += &format!(" [{name}] "),
            "image" if !name.is_empty() => line += &format!(" [picture: {name}] "),
            "heading" => {
                flush(&mut line);
                let level = rest.split("level=").nth(1).and_then(|n| n.chars().next()?.to_digit(10)).unwrap_or(1);
                line = format!("{} {name}", "#".repeat(level as usize));
                flush(&mut line);
            }
            "cell" | "columnheader" | "rowheader" | "gridcell" => {
                if !line.is_empty() {
                    line += " | ";
                }
                line += &name;
            }
            "textbox" | "searchbox" | "combobox" | "spinbutton" | "slider" => {
                line += &format!(" [field: {name}] ");
                under = Some(depth);
            }
            "checkbox" | "radio" | "switch" => line += &format!(" [{} {name}] ", if rest.contains("checked=true") { "x" } else { " " }),
            "emphasis" | "strong" | "code" | "generic" | "LabelText" | "mark" | "superscript" | "subscript" | "time" | "abbr" => line += &name,
            // A paragraph, a row, a list item, a part of the page.
            _ => {
                block = Some(depth);
                if role != "paragraph" || !line.ends_with("• ") {
                    flush(&mut line);
                }
                line += &name;
                if !name.is_empty() {
                    flush(&mut line);
                }
            }
        }
    }
    flush(&mut line);
    out.join("\n")
}

// ---------- addresses ----------

/// An address that may be opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub text: String,
    pub host: String,
    port: String,
    rest: String,
}

/// Words as a part of an address.
fn in_address(words: &str) -> String {
    words.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else if b == b' ' { "+".into() } else { format!("%{b:02X}") }).collect()
}

/// Only web pages of the internet. The words of the refusal are for the model.
pub fn address(raw: &str) -> Result<Address, &'static str> {
    const FORM: &str = "url must be one of: a full web address that starts with https:// or http://.";
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > MAX_ADDRESS || raw.starts_with('-') || raw.chars().any(|c| c.is_whitespace() || c.is_control() || "\\\"<>^`{|}".contains(c)) {
        return Err(FORM);
    }
    let lower = raw.to_ascii_lowercase();
    let (scheme, rest) = match raw.split_once("://") {
        Some(_) if lower.starts_with("https://") => ("https", &raw[8..]),
        Some(_) if lower.starts_with("http://") => ("http", &raw[7..]),
        // `example.com/?to=http://…` has none itself.
        Some((s, _)) if !s.contains(['/', '?', '#']) || s.contains(':') => return Err(FORM),
        _ => ("https", raw),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (place, path) = rest.split_at(end);
    if place.contains('@') {
        return Err("The address has a name or a password in it, so it is not opened. Tell the user.");
    }
    let (host, port) = match place.rfind(':') {
        Some(i) if !place.ends_with(']') => (&place[..i], &place[i + 1..]),
        _ => (place, ""),
    };
    let host = host.to_lowercase();
    if host.is_empty() || host.contains('%') || (host.contains(':') && !host.starts_with('[')) || !port.chars().all(|c| c.is_ascii_digit()) || (place.ends_with(':')) {
        return Err(FORM);
    }
    let port = if port == if scheme == "https" { "443" } else { "80" } { "" } else { port };
    let path = if path.is_empty() { "/" } else { path };
    let colon = if port.is_empty() { "" } else { ":" };
    Ok(Address { text: format!("{scheme}://{host}{colon}{port}{}{path}", if path.starts_with('/') { "" } else { "/" }), port: port.into(), rest: path.trim_end_matches('/').to_string(), host })
}

impl Address {
    /// This PC or the home network, as far as the address itself tells. A name is not looked up
    /// here: that alone could carry data out. Firefox checks it again (`PAC`).
    pub fn private(&self) -> bool {
        let h = self.host.trim_end_matches('.');
        if let Some(v6) = h.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            return v6.parse::<Ipv6Addr>().map_or(true, |a| match a.to_ipv4_mapped() {
                Some(a) => !public4(a),
                None => a.is_loopback() || a.is_unspecified() || a.segments()[0] >= 0xfc00 || a.segments()[..6] == [0; 6],
            });
        }
        // `127.1`, `2130706433` and `0x7f.1` are numbers for a browser too.
        let last = h.rsplit('.').next().unwrap_or("");
        if last.starts_with("0x") || last.chars().all(|c| c.is_ascii_digit()) {
            return h.parse::<Ipv4Addr>().map_or(true, |a| !public4(a));
        }
        !h.contains('.') || [".local", ".localhost", ".internal", ".lan", ".home.arpa"].iter().any(|e| h.ends_with(e))
    }

    fn site(&self) -> (&str, &str) {
        (self.host.strip_prefix("www.").unwrap_or(&self.host), &self.port)
    }

    /// May it be opened without a question? An address can carry data out of this PC. The user wrote
    /// this one, or its site and nothing was read yet that could have made the rest of it.
    pub fn asked_for(&self, request: &str, read: bool) -> bool {
        // Letters that look like others.
        if !self.host.is_ascii() {
            return false;
        }
        request
            .split(|c: char| c.is_whitespace() || "\"'<>()[]{}“”‘’«»,;|".contains(c))
            .filter_map(|w| address(w.trim_end_matches(['.', '!', '?', ':', '*', '_'])).ok())
            .any(|a| a.site() == self.site() && (!read || a.rest == self.rest))
    }
}

fn public4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_private() || a.is_loopback() || a.is_link_local() || o[0] == 0 || o[0] >= 224 || (o[0] == 100 && (64..128).contains(&o[1])))
}
