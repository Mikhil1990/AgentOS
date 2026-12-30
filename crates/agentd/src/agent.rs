//! One request from start to end: state summary, model turns, read actions, answer. Everything goes
//! into the record as it happens (D63).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use agentos_core::chat::{Msg, Role};
use agentos_core::parse;
use agentos_core::render::{self, Format, SYSTEM_TEXT_NATIVE, json_str};
use agentos_core::server::native_messages;
use agentos_core::stream::{self, StreamError, Turn};
use agentos_core::types::{AgentAction, Data, LastAction, OrNone, Ordered, Outcome, RecentFile, Scalar, State, User};
use agentos_core::vocab::{Arg, Vocab};

use crate::actions::{Actions, Done, Has, arg, blank, err, is_change, offered, plain, web_address};
use crate::aside::{self, ALL, ALL_FAILED, Answer, Card, FAILED, Hub, News, Reads, STALE, Sent, Work, guard, version};
use crate::changes::{OPEN_FOUND, Undo};
use crate::claude::{self, Claude};
use crate::clock::{self, Clock};
use crate::config::Config;
use crate::editor::Chosen;
use crate::forms;
use crate::goes_on;
use crate::llama::{self, Llama, LoadError};
use crate::queue::Job;
use crate::signer;
use crate::thread;
use crate::record::Record;
use crate::browser::Spot;
use crate::tool::Broken;
use crate::vault::{self, WORD};
use crate::runs::{self, why};
use crate::workflows::{self, By, State as Marked, Workflow};

const SEED: u32 = 1;
const MAX_TOKENS: u32 = 2048;
const CUT: &str = "(Cut short: the answer reached the length limit.)";
/// How long the old version of a changed file is kept for the undo.
const KEEP_DAYS: i64 = 90;
const DAY: Duration = Duration::from_secs(86_400);
const MAX_BAD_IN_ROW: u32 = 3;
const KEEP_RESULTS: usize = 3;
const LONG_RESULT: usize = 600;
/// Characters of a long result that stay when it is taken out.
const KEPT_HEAD: usize = 300;
const CLEARED: &str = "… (the rest was taken out to save space; make the call again if you need it)</result>";
/// Rows of a result that the window shows.
const SHOWN_ROWS: usize = 4;
/// When another program waits for the model: how long we keep it between requests, and when idle.
const KEEP_BUSY: Duration = Duration::from_secs(30);
const KEEP_IDLE: Duration = Duration::from_secs(3);
/// How often we look again for free memory, and how long after a failed load we try once more.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// Questions to the user in one request (D87), and choices that become buttons.
const MAX_QUESTIONS: u32 = 5;
/// Claude works through long forms, with something open on each page.
const CLAUDE_QUESTIONS: u32 = 20;
/// An answer is recorded and goes to a model, so a password is never one (D106).
const NO_PASSWORD: &str = "Never ask for a password: what the user answers is written down. Ask only for the user name, if you need it. When REQUEST wants a sign-in, fill the password field with page.fill and the words saved password, such as e2 = saved password. Else tell the user to sign in in the browser window.";
const SIGN_IN: &str = "This page has a password field. When REQUEST wants a sign-in or a new account, fill it with page.fill and just these words: e2 = saved password (with its own handle). This program puts the real one in after the user's yes. Never ask for a password. When REQUEST wants no sign-in, tell the user that the page needs one.";
/// "Next" is the same button on each page of a form. So often it may be pressed, when the page was read in between.
const SAME_CLICKS: usize = 15;
const MAX_CHOICES: usize = 4;
/// So long a request waits for a change before it steps aside.
const AT_ONCE: Duration = Duration::from_secs(2);
/// Last actions that are kept of each program. The model sees the newest that still hold.
const KEEP_LAST: usize = 20;
const SHOWN_LAST: usize = 5;
const FIRST_TRY: &str = "This saved workflow is new. Please check the answer, and mark it Good or Wrong.";
const REFUSED: &str = "No workflow was saved, because you refused a step and the request ended there.";
const IN_PARTS: &str = "No workflow was saved, because this request was done in parts. What was learned about the pages is saved.";
/// The page was worked on by hand or by Claude, and the model did not read it since.
const AGED: &str = "not run: the page was changed after it was read";
const FOUND: &str = "allow: found by the search that the user allowed";
const SAVED_ASK: &str = "asked by the service for the saved workflow";
/// The user did not say yes to a step of a form whose workflow is saved already.
const FORM_REFUSED: &str = "The workflow of this form stays as it is, because you refused a step and the request ended there.";
/// The saved way ends on this page (D105).
const PAST: &str = "The saved workflow ends here: nobody has done this page or what comes after it. Before anything else on it call ask: say which page this is and what you would do there, and let the user decide.";
/// One step of Claude, and the writing of a workflow.
pub const CLAUDE_STEP: Duration = Duration::from_secs(120);
/// In the record: the call was a question to the user.
const ASKED: &str = "asked the user";
const YOU_DECIDE: &str = "You decide. Take what fits best, and say in your answer what you took.";
const THINKING_EVERY: Duration = Duration::from_millis(150);

/// What the window is told.
#[derive(Debug, Clone)]
pub enum Event {
    /// `off`, `waiting` (another program has the model, or memory is short), `loading`, `ready`, `busy`, `failed` and a text.
    State(&'static str, String),
    /// Request, step number, kind (`thinking`, `call`, `result`, `files` = what happened to files in all,
    /// `claude` = Claude does it, `lent` and `back` = it has only a part of it, `told` = the user says what to do, `question` = to the user, `answer` = of the user, `note`, `workflow` =
    /// one was saved or not, after the end), text.
    Step(i64, u32, &'static str, String),
    /// Request, kind (`reply`, `suggest`, `cancelled`, `error`, `stopped`), text.
    Finished(i64, String, String),
    /// Request and how many are before it; 0 = it runs now.
    Queued(i64, u32),
    /// Request, where its question to the user stands (`locked` = another change to the same file is
    /// not over, `waiting` = another question is open, `open`, `closed` = no window shows it,
    /// `answered`), and what is asked.
    Approval(i64, &'static str, String),
    /// The user is asked something in words. An answer is no approval.
    Asks(i64, Card),
}

pub struct Agent {
    cfg: Config,
    vocab: Vocab,
    offered: Vec<&'static str>,
    tools: Vec<String>,
    actions: Actions,
    hub: Arc<Hub>,
    /// The last look for old versions to delete.
    cleaned: Option<Instant>,
    clock: Clock,
    llama: Llama,
    claude: Option<Claude>,
    /// What Claude did, until a workflow is made of it.
    lesson: Option<Lesson>,
    /// The requests that stepped aside.
    aside: Vec<Running>,
    /// The newest first.
    last_actions: Vec<Past>,
    last_used: Instant,
    loaded: Instant,
    looked: Instant,
    state: &'static str,
    /// The state and text last sent out.
    said: (&'static str, String),
}

struct Lesson {
    id: i64,
    steps: u32,
    conv: Vec<Msg>,
    /// The questions of Claude with the answers.
    answers: Vec<(String, Answer)>,
    /// The private results that Claude got: no workflow may repeat them.
    private: Vec<String>,
    /// But these addresses it may name.
    sites: Vec<String>,
    /// Its workflow is one of a form, and is written already: only the words are missing.
    form: Option<FormLesson>,
}

struct FormLesson {
    name: String,
    request: String,
    strict: Vec<String>,
    seen: forms::Seen,
    mine: HashSet<String>,
}

/// An action of an earlier request.
struct Past {
    program: String,
    /// The number of a change that was made.
    change: Option<i64>,
    line: AgentAction,
}

/// A request with all it needs to go on later.
struct Running {
    job: Job,
    program: String,
    conv: Vec<Msg>,
    /// Each call with the place of its result in `conv`; true = a change that the user was asked about.
    made: Vec<(String, Vec<(String, String)>, usize, bool)>,
    /// What was pressed since a page was last read. The same button is there on each page of a long
    /// form, so only these are repeats (D100). true = the user was asked, so it was really pressed.
    pressed: Vec<(Vec<(String, String)>, bool)>,
    /// The user said no to a change: no other way is tried (D35).
    denied: bool,
    /// Unreadable answers of the model in a row.
    bad: u32,
    step: u32,
    /// It may go on to this step. More when the user lets a stuck one go on.
    limit: u32,
    /// Of the time limit. Waiting does not count.
    left: Duration,
    reads: Reads,
    /// What the user wrote for this request: all of it, or only the values when a workflow was started with
    /// its button. The guards go by this (D109).
    words: String,
    /// It was started with the button of a workflow.
    picked: bool,
    /// The user did not allow a folder: this request may not ask for another one.
    no_folder: Arc<AtomicBool>,
    /// The user said "Allow all": the rest of this request asks no more (D98).
    all: Arc<AtomicBool>,
    /// Something was read, so text of strangers may stand in the conversation.
    read: bool,
    wait: Option<Wait>,
    /// Questions to the user so far.
    asked: u32,
    /// Those of Claude, with the answers.
    answers: Vec<(String, Answer)>,
    /// A saved workflow is used that nobody has marked yet.
    first_try: bool,
    /// The addresses that a search with a yes found, and how many of them may still be opened.
    found: Vec<(Vec<String>, usize)>,
    /// The tabs that this request opened. Claude may read only these.
    tabs: Vec<String>,
    /// The private texts that the user was asked about, and those that Claude got (D91).
    sent: Sent,
    private: Vec<String>,
    /// The addresses that were opened without a question. They stand in the request or in a search.
    sites: Vec<String>,
    /// The user refused a step, and nothing worked after it: there is no way to learn from.
    refused: bool,
    /// What it did in web pages, for the notes (D102).
    trail: crate::sites::Shared,
    /// It goes on from one that broke off: what was pressed there and may have sent something (D103).
    pressed_before: Arc<Vec<String>>,
    went_on: bool,
    /// Under which key the answer to the question now is saved (D104).
    key: Option<Key>,
    /// The key had another value: the key, the new one and the old one. The user is asked which is right.
    which: Option<(String, String, String)>,
    /// Keys that the model was sent to, instead of asking the user.
    told: Vec<String>,
    /// What the user answered.
    said: Vec<String>,
    /// The model has the list of keys.
    data_told: bool,
    /// Said that no page can be read, because of the keyring.
    blind_said: bool,
    /// The local model was told how a password field is filled.
    sign_told: bool,
    new_keys: Arc<Mutex<Vec<String>>>,
    /// The pages of a form that it finished, and those of the requests before it.
    led: Vec<goes_on::Led>,
    /// The saved workflow of the form that it fills in.
    form: Option<String>,
    /// That workflow is not finished: its pages. After them the user is asked.
    known: Option<Vec<String>>,
    /// It is past them, and the user was not asked yet.
    past: bool,
    /// Questions of Claude that a workflow of a form can ask before the start.
    asks: Vec<workflows::Ask>,
    /// The request, what the user was asked, and the keys that were read with vault.get (D106).
    heard: Vec<String>,
    /// The private results that are no web pages, and what the pages showed.
    strict: Vec<String>,
    seen: forms::Seen,
    /// The actions of the saved workflow that it follows, and the step it was at last.
    way: Vec<String>,
    at: usize,
    /// It filled in fields. A search box or a list of results with "Next" is no form.
    filled: bool,
    /// The last change in a page did not work, and why. Without another one an answer is no end (D112).
    failed: Option<&'static str>,
    /// Fields of the page that is open that are not right, as the page says it: why, by handle.
    wrong: HashMap<String, &'static str>,
    /// The last button did not lead on from the page.
    stayed: bool,
    /// Handles that were shown before this place in `conv` are of a page that somebody else worked on.
    fresh: usize,
    /// Claude does a part of it: what the local model had. And that part is over.
    lent: Option<Box<Lent>>,
    part_over: bool,
}

/// What waits while Claude does a part of a request of the local model.
struct Lent {
    conv: Vec<Msg>,
    made: Vec<(String, Vec<(String, String)>, usize, bool)>,
    all: Arc<AtomicBool>,
    data_told: bool,
    past: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Key {
    Normal(String),
    Secret(String),
}

impl Event {
    /// The same, with no secret value of the vault in it.
    pub fn without(self, v: &vault::Vault) -> Event {
        match self {
            Event::Step(id, n, k, t) => Event::Step(id, n, k, v.hide(&t)),
            Event::Finished(id, k, t) => Event::Finished(id, k, v.hide(&t)),
            Event::Approval(id, k, t) => Event::Approval(id, k, v.hide(&t)),
            Event::Asks(id, mut c) => {
                c.questions.iter_mut().for_each(|q| q.0 = v.hide(&q.0));
                Event::Asks(id, c)
            }
            e => e,
        }
    }
}

/// What a request waits for while it stands aside.
enum Wait {
    Change(Change),
    /// The user's answer to the question that this call asked.
    Answer(i64, Receiver<Vec<Answer>>),
    /// Which value of a key is right: the key and the new value.
    Which(String, String, Receiver<Vec<Answer>>),
    /// The answers that a saved workflow needs. The model has not started yet.
    Saved(Box<Workflow>, i64, Receiver<Vec<Answer>>),
    /// It is stuck or paused: how the user lets it go on, and the words.
    Held(Receiver<Vec<Answer>>),
    /// Whether Claude gets what was done so far, before it does a part. With its own "Allow all".
    Share(Receiver<News>, Arc<AtomicBool>),
    /// Whether Claude gets the earlier answers of the local model (D113), before it starts.
    Earlier(Receiver<News>),
}

/// The change that a request waits for.
struct Change {
    call: parse::Call,
    id: i64,
    /// Tokens of the turn that made the call.
    tokens: i64,
    news: Receiver<News>,
}

enum Flow {
    End(End),
    /// It stepped aside.
    Aside,
}

pub struct End {
    pub kind: String,
    pub text: String,
    /// When the service ended it: a word of `runs::why`. Else empty.
    pub why: &'static str,
}

#[derive(Clone)]
pub enum Stop {
    Cancelled,
    /// The user paused it while the model was thinking.
    Paused,
    /// The time limit of a request.
    Late,
    Error(String),
}
impl From<String> for Stop {
    fn from(s: String) -> Stop {
        Stop::Error(s)
    }
}

impl Agent {
    pub fn new(cfg: Config, actions: Actions, hub: Arc<Hub>) -> Result<Agent, String> {
        let vocab = vocab()?;
        let offered = offered(Has { office: actions.office.is_some(), browser: actions.browser.is_some(), mail: actions.mail.is_some(), calendar: actions.calendar.is_some(), logs: actions.logs.is_some() });
        let tools = offered.iter().map(|n| render::tool_schema(n, &vocab).ok_or(format!("`{n}` is not in the vocabulary"))).collect::<Result<_, _>>()?;
        let llama = Llama::new(cfg.port);
        let claude = match Claude::new(&cfg) {
            Some(Err(e)) => {
                eprintln!("Claude: {e}. It cannot be asked.");
                None
            }
            c => c.and_then(Result::ok),
        };
        Ok(Agent { cfg, vocab, offered, tools, actions, hub, cleaned: None, clock: Clock::new()?, llama, claude, lesson: None, aside: Vec::new(), last_actions: Vec::new(), last_used: Instant::now(), loaded: Instant::now(), looked: Instant::now(), state: "off", said: ("off", String::new()) })
    }

    pub fn claude(&self) -> Option<Claude> {
        self.claude.clone()
    }

    /// What is switched on, for the examples in the window.
    pub fn areas(&self) -> Vec<String> {
        let has = |a: &str| self.offered.iter().any(|o| o.starts_with(a));
        [("files", "files.find"), ("documents", "docs."), ("web", "web.open"), ("email", "email."), ("calendar", "calendar."), ("claude_logs", "claude.")].into_iter().filter(|(_, a)| has(a)).map(|(n, _)| n.to_string()).collect()
    }

    fn rec(&self) -> MutexGuard<'_, Record> {
        guard(&self.hub.record)
    }

    fn emit(&self, e: Event) {
        let _ = self.hub.events.send(e);
    }

    fn set_state(&mut self, s: &'static str, text: &str) {
        // The reason of a wait can change.
        if self.state != s || s == "waiting" {
            if self.said != (s, text.to_string()) && s != "busy" && !(s == "ready" && self.state == "busy") {
                let _ = self.rec().event(None, &format!("model {s}"), text);
            }
            self.state = s;
            if self.said != (s, text.to_string()) {
                self.said = (s, text.to_string());
                self.emit(Event::State(s, text.to_string()));
            }
        }
    }

    /// Loads the model; when that fails, once more after a moment.
    fn load(&mut self, cancel: &AtomicBool) -> Result<(), LoadError> {
        match self.load_once(cancel) {
            Err(LoadError::Failed(_)) if !cancel.load(Ordering::Relaxed) => {
                std::thread::sleep(LOOK_AGAIN);
                self.load_once(cancel)
            }
            r => r,
        }
    }

    /// Waits for the model lock and for free memory. A cancel stops the wait, not the load.
    fn load_once(&mut self, cancel: &AtomicBool) -> Result<(), LoadError> {
        self.last_used = Instant::now();
        let mut sign = None;
        let r = loop {
            let fresh = !self.llama.running();
            match self.llama.start(&self.cfg) {
                Ok(()) => {
                    if fresh {
                        self.loaded = Instant::now();
                    }
                    if fresh || self.state != "ready" {
                        self.set_state("loading", "Loading the model");
                    }
                    drop(sign);
                    break self.llama.ready(cancel);
                }
                Err(LoadError::Busy) => {
                    self.set_state("waiting", "Another AgentOS session uses the model.");
                    if cancel.load(Ordering::Relaxed) {
                        return Err(LoadError::Cancelled);
                    }
                    sign = sign.or_else(llama::wait_sign);
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(LoadError::NoRoom(why)) => {
                    sign = None;
                    self.looked = Instant::now();
                    self.set_state("waiting", &why);
                    while self.looked.elapsed() < LOOK_AGAIN {
                        if cancel.load(Ordering::Relaxed) {
                            return Err(LoadError::Cancelled);
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                Err(e) => break Err(e),
            }
        };
        match &r {
            Ok(()) => self.set_state("ready", ""),
            Err(LoadError::Failed(e)) => self.set_state("failed", e),
            Err(_) => {}
        }
        r
    }

    /// Starts the load ahead of a request and does not wait for it; `tick` sees the end.
    pub fn preload(&mut self) {
        let _ = self.load_once(&AtomicBool::new(true));
    }

    /// Between two requests: lets another program have the model if it waits and we had our time.
    pub fn give_way(&mut self) {
        self.give_way_after(KEEP_BUSY);
    }

    fn give_way_after(&mut self, keep: Duration) {
        if self.llama.running() && self.loaded.elapsed() > keep && llama::wanted() {
            self.llama.stop();
            self.set_state("off", "Another AgentOS session needed the model");
            // Do not take it back before the other one had time to see that it is free.
            let t = Instant::now();
            while !llama::taken() && llama::wanted() && t.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// The second browser goes with the last request of Claude, so its memory is free again.
    fn tidy(&mut self) {
        {
            let q = guard(&self.hub.queue);
            self.aside.retain(|r| q.knows(r.job.id));
        }
        if !self.aside.iter().any(|r| r.job.claude) {
            self.actions.close_empty();
        }
    }

    /// Called often while nothing runs: notices a finished load, a dead server, and idle time.
    pub fn tick(&mut self) {
        self.tidy();
        if self.cleaned.is_none_or(|c| c.elapsed() > DAY) {
            self.cleaned = Some(Instant::now());
            let r = self.rec().clean(&self.hub.backups, clock::now_ms() - KEEP_DAYS * 86_400_000);
            if let Err(e) = r {
                eprintln!("old versions: {e}");
            }
        }
        match self.state {
            "loading" if !self.llama.running() => self.set_state("failed", "The model server stopped while loading."),
            "loading" => self.preload(),
            "waiting" if self.looked.elapsed() > LOOK_AGAIN => {
                self.looked = Instant::now();
                if !llama::taken() && llama::no_room(&self.cfg).is_none() {
                    self.set_state("off", "");
                }
            }
            "ready" if !self.llama.running() => self.set_state("failed", "The model server stopped."),
            "ready" if self.cfg.unload_after_minutes > 0 && self.last_used.elapsed() > Duration::from_secs(60 * self.cfg.unload_after_minutes) => {
                self.llama.stop();
                self.set_state("off", "Unloaded after a quiet time");
            }
            "ready" if self.last_used.elapsed() > KEEP_IDLE => self.give_way_after(KEEP_IDLE),
            _ => {}
        }
    }

    pub fn handle(&mut self, job: Job, program: String) {
        let id = job.id;
        // Some that stepped aside were stopped there.
        {
            let q = guard(&self.hub.queue);
            self.aside.retain(|r| q.knows(r.job.id));
        }
        if let Some(change) = job.undo {
            let r = self.rec().run(id).and_then(|()| self.actions.twin());
            return match r {
                Ok(a) => self.hub.start_undo(&job, change, program, a),
                Err(e) => self.end(id, Err(Stop::Error(e)), false),
            };
        }
        let claude = job.claude;
        let r = if job.back { self.go_on(id) } else if claude { self.ask_claude(job, program) } else { self.request(job, program) };
        self.last_used = Instant::now();
        let r = match r {
            Ok(Flow::Aside) => return self.rest(),
            Ok(Flow::End(e)) => Ok(e),
            Err(e) => Err(e),
        };
        self.end(id, r, self.state == "failed" && !claude);
        self.tidy();
        if let Some(l) = self.lesson.take() {
            self.learn(l);
        }
    }

    /// The model has nothing to do now.
    fn rest(&mut self) {
        if self.llama.running() && self.state == "busy" {
            self.set_state("ready", "");
        }
    }

    /// `no_model`: it could not be loaded, so the queue makes a pause.
    fn end(&mut self, id: i64, r: Result<End, Stop>, no_model: bool) {
        let (kind, shown) = self.hub.save(id, r, self.cfg.max_seconds);
        self.rest();
        // Free for the next request before the window hears that this one ended.
        {
            let mut q = guard(&self.hub.queue);
            q.done();
            // Else every waiting request would fail for the same reason.
            if no_model {
                q.pause();
            }
        }
        self.emit(Event::Finished(id, kind, shown));
    }

    fn state_summary(&mut self, program: &str) -> State {
        let now = clock::now();
        let user = Some(self.hub.signer.get()).filter(|n| !n.is_empty()).unwrap_or_else(signer::computer);
        let recent_files = self.actions.recent(5).into_iter().map(|(h, path, modified)| RecentFile { h, path, modified, open_in: None }).collect();
        let last_actions = still_true(&self.last_actions, program, |id| self.rec().undo_of(id).ok().flatten().and_then(|t| Undo::from_text(&t)).is_some_and(|u| u.holds()));
        State {
            time: self.clock.state_time(now),
            user: User { name: user, home: self.actions.guard.home.display().to_string() },
            // GNOME on Wayland does not tell other programs about windows and selections.
            active: OrNone::None,
            windows: vec![],
            recent_files,
            selection: OrNone::None,
            pending: vec![],
            last_actions,
        }
    }

    /// Loads the model for a request, if it is not there.
    fn need_model(&mut self, cancel: &AtomicBool) -> Result<(), Stop> {
        self.load(cancel).map_err(|e| match e {
            LoadError::Failed(e) => Stop::Error(e),
            _ => Stop::Cancelled,
        })?;
        self.set_state("busy", "");
        Ok(())
    }

    fn request(&mut self, job: Job, program: String) -> Result<Flow, Stop> {
        let (id, text) = (job.id, &job.text);
        self.rec().run(id)?;
        self.hub.vault.refresh();
        let state = render::state_block(&self.state_summary(&program));
        self.rec().input(id, &state, &format!("[{}]", self.tools.join(",")))?;
        self.need_model(&job.cancel)?;
        if self.rec().went_on(id)?.is_some() {
            let mut r = self.fresh(job, program, Vec::new());
            let way = [self.helped(&mut r)?, self.from_before(&mut r)?].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
            r.conv = opening(&state, &way, &r.job.text);
            return self.work(r);
        }
        if self.rec().reference(id)?.is_some() {
            let mut r = self.fresh(job, program, Vec::new());
            let way = self.helped(&mut r)?.unwrap_or_default();
            r.conv = opening(&state, &way, &r.job.text);
            return self.work(r);
        }
        let picked = self.rec().chosen(id)?;
        if let Some(c) = picked {
            let mut r = self.fresh(job, program, Vec::new());
            let way = self.follow(&mut r, &c)?;
            r.conv = opening(&state, &way, &r.job.text);
            return self.work(r);
        }
        let Some((turn, mut w)) = self.choose(id, text, &job.cancel)? else {
            let conv = opening(&state, "", text);
            return self.work(self.fresh(job, program, conv));
        };
        self.hub.workflows.seen(&w)?;
        self.rec().workflow(id, &w.name)?;
        self.emit(Event::Step(id, 0, "note", format!("Uses the saved workflow \"{}\"", w.title)));
        for a in &w.asks {
            if let Some(t) = a.kept() {
                self.emit(Event::Step(id, 0, "note", format!("{} You always answer: {t}", a.question)));
            }
        }
        let mut r = self.fresh(job, program, Vec::new());
        r.first_try = w.state == Marked::New;
        self.uses_form(&mut r, &w);
        self.from_vault(&mut r, &mut w);
        // The service asks, so it does not depend on the model.
        let open: Vec<_> = w.asks.iter().filter(|a| a.kept().is_none()).map(|a| (a.question.clone(), a.options.clone())).collect();
        if open.is_empty() {
            r.conv = opening(&state, &w.block(&w.asks.iter().map(|a| a.answer.clone()).collect::<Vec<_>>()), &r.job.text);
            return self.work(r);
        }
        let call = self.rec().call(turn, "ask", "{}", &format!("{{\"workflow\":{}}}", json_str(&w.name)))?;
        self.rec().call_end(call, SAVED_ASK, "", "")?;
        let answers = self.hub.ask(&r.job, call, Card { kind: "saved".into(), questions: open })?;
        r.wait = Some(Wait::Saved(Box::new(w), call, answers));
        self.aside.push(r);
        Ok(Flow::Aside)
    }

    /// The user started exactly this workflow with its button, with the values and answers in `c` (D109).
    /// Returns what the model gets of it.
    fn follow(&mut self, r: &mut Running, c: &Chosen) -> Result<String, Stop> {
        let id = r.job.id;
        let gone = || Stop::Error("This workflow is not there any more, or it is not right. Look under Workflows.".into());
        let mut w = self.workflows().into_iter().find(|w| w.name == c.name).ok_or_else(gone)?;
        self.hub.workflows.seen(&w)?;
        self.rec().workflow(id, &w.name)?;
        self.emit(Event::Step(id, 0, "note", format!("Uses the saved workflow \"{}\", as you chose", w.title)));
        (r.picked, r.words, r.heard) = (true, c.typed(), vec![c.typed()]);
        r.first_try = w.state == Marked::New && !r.job.claude;
        self.uses_form(r, &w);
        self.from_vault(r, &mut w);
        let web = w.steps.iter().any(|s| ["page.fill", "page.type"].contains(&s.action.as_str()));
        let (mut said, mut told) = (Vec::new(), Vec::new());
        for a in &w.asks {
            // After `from_vault` a question can also have the key of My data as its answer.
            let kept = Some(a.answer.clone()).filter(|t| !t.is_empty() && (a.kept().is_some() || t.starts_with(WORD)));
            let answer = match c.answers.iter().find(|x| x.0 == a.name) {
                Some((_, t)) if t.is_empty() => None,
                Some((_, t)) => {
                    told.push((a.question.clone(), t.clone()));
                    r.said.push(t.clone());
                    r.heard.push(a.question.clone());
                    // Only the key goes to the model, when the value is saved.
                    Some(self.hub.vault.key_for(t).filter(|_| web).map_or_else(|| t.clone(), |k| format!("{WORD}{k}")))
                }
                None => kept.inspect(|t| {
                    if !t.starts_with(WORD) {
                        r.heard.push(a.question.clone());
                    }
                }),
            };
            said.push(answer.unwrap_or_else(|| workflows::LATER.into()));
        }
        // The answers stand in the record like those of a card. One that goes on has them there already.
        if !told.is_empty() && self.rec().went_on(id)?.is_none() {
            let turn = self.rec().turn(id, 0, "")?;
            let call = self.rec().call(turn, "ask", "{}", &format!("{{\"workflow\":{}}}", json_str(&w.name)))?;
            for (q, a) in told {
                let n = self.rec().question(id, call, &q, "")?;
                self.rec().question_end(n, &a, false)?;
                self.emit(Event::Step(id, 0, "question", q));
                self.emit(Event::Step(id, 0, "answer", a));
            }
            self.rec().call_end(call, SAVED_ASK, "", "")?;
        }
        Ok(w.block_for(&said, r.job.claude))
    }

    /// Of the questions of a workflow for web forms, those that My data answers are not asked. A secret value is never
    /// asked here, where the answer is text for the model, and a declaration is asked each time.
    fn from_vault(&self, r: &mut Running, w: &mut Workflow) {
        let form = w.steps.iter().any(|s| ["page.fill", "page.type"].contains(&s.action.as_str()));
        for a in &mut w.asks {
            let v = &self.hub.vault;
            let secret = vault::wants_secret(&a.question, &a.name, !a.options.is_empty());
            let known = v.get(secret.as_deref().unwrap_or(&a.name)).filter(|e| form && (e.secret || vault::may_save(&a.question, &a.name)));
            if vault::declares(&a.question) {
                a.set("");
            } else if let Some(e) = known {
                self.emit(Event::Step(r.job.id, 0, "note", format!("Not asked, because it is in My data: {}", e.key)));
                r.told.push(e.key.clone());
                a.set(&format!("{WORD}{}", e.key));
            } else if secret.is_some() {
                a.set("not asked yet; ask the user when the field is there");
            }
        }
    }

    /// The user answered what a saved workflow needs: now the model can start.
    fn begin(&mut self, r: &mut Running, w: &Workflow, call: i64, answers: Vec<Answer>) -> Result<(), Stop> {
        let mut new = answers.into_iter();
        let mut said = Vec::new();
        for a in &w.asks {
            let Some((t, keep)) = (match a.kept() {
                Some(t) => Some((t.to_string(), false)),
                None => new.next(),
            }) else {
                return Err(Stop::Error("An answer is missing.".into()));
            };
            if a.kept().is_none() {
                self.emit(Event::Step(r.job.id, 0, "question", a.question.clone()));
                self.emit(Event::Step(r.job.id, 0, "answer", if t.is_empty() { "It is in my request".into() } else { t.clone() }));
            }
            if keep && !t.is_empty() {
                self.hub.workflows.update(&w.name, By::owner("A question is always answered the same"), |w| w.asks.iter_mut().filter(|x| x.name == a.name).for_each(|x| x.set(&t)))?;
            }
            r.said.push(t.clone());
            r.heard.push(a.question.clone());
            said.push(t);
        }
        let state = render::state_block(&self.state_summary(&r.program));
        let way = w.block(&said);
        self.rec().call_end(call, SAVED_ASK, &way, "")?;
        r.conv = opening(&state, &way, &r.job.text);
        Ok(())
    }

    fn fresh(&self, job: Job, program: String, conv: Vec<Msg>) -> Running {
        let left = Duration::from_secs(if job.claude { self.cfg.claude_seconds } else { self.cfg.max_seconds });
        let mut trail = crate::sites::Trail::default();
        [self.hub.signer.get(), signer::computer()].iter().for_each(|n| trail.private(n));
        let words = job.text.clone();
        let limit = if job.claude { self.cfg.claude_steps } else { self.cfg.max_steps };
        Running { limit, failed: None, wrong: HashMap::new(), stayed: false, fresh: 0, lent: None, part_over: false, heard: vec![words.clone()], words, picked: false, trail: Arc::new(trail.into()), job, program, conv, made: Vec::new(), pressed: Vec::new(), denied: false, bad: 0, step: 0, left, reads: Reads::default(), no_folder: Arc::default(), all: Arc::default(), read: false, wait: None, asked: 0, answers: Vec::new(), first_try: false, found: Vec::new(), tabs: Vec::new(), sent: Sent::default(), private: Vec::new(), sites: Vec::new(), refused: false, pressed_before: Arc::default(), went_on: false, key: None, which: None, told: Vec::new(), said: Vec::new(), data_told: false, blind_said: false, sign_told: false, new_keys: Arc::default(), led: Vec::new(), form: None, known: None, past: false, asks: Vec::new(), strict: Vec::new(), seen: forms::Seen::default(), filled: false, way: Vec::new(), at: 0 }
    }

    /// Which saved workflow fits? The local model says it, with the same first part of the prompt as
    /// always, so the server can reuse that. No clear answer = none.
    fn choose(&mut self, id: i64, text: &str, cancel: &AtomicBool) -> Result<Option<(i64, Workflow)>, Stop> {
        let mut list = self.workflows();
        // The workflow of a form is only for its own site.
        let sites = forms::sites_in(text);
        list.retain(|w| w.state != Marked::Paused && w.form.as_ref().is_none_or(|f| sites.contains(&f.site.to_lowercase())));
        if list.is_empty() {
            return Ok(None);
        }
        let conv = [Msg { role: Role::System, text: String::new() }, Msg { role: Role::User, text: workflows::choice(&list, text) }];
        let (turn_id, turn) = self.turn(id, 0, &conv, cancel, &AtomicBool::new(false), Instant::now() + Duration::from_secs(self.cfg.max_seconds))?;
        let answer = parse::parse(&turn.call_text(), Format::B).filter(|c| c.action == "reply").and_then(|c| arg(&c.args, "text").map(str::to_string));
        Ok(answer.and_then(|a| workflows::chosen(&a, &list)).map(|i| (turn_id, list.swap_remove(i))))
    }

    /// The saved ones whose actions are there now.
    fn workflows(&self) -> Vec<Workflow> {
        self.hub.workflows.all(&self.vocab, &self.claude_may())
    }

    /// What Claude may do here now.
    fn claude_may(&self) -> Vec<&'static str> {
        claude::MAY.into_iter().filter(|a| self.offered.contains(a)).collect()
    }

    /// Claude does the request with our actions. It gets the request and the time, and of private results
    /// only what the user sends.
    fn ask_claude(&mut self, job: Job, program: String) -> Result<Flow, Stop> {
        let id = job.id;
        self.rec().run(id)?;
        self.hub.vault.refresh();
        if self.claude.is_none() {
            return Err(Stop::Error("Claude is not set up. Name its program with `claude:` in the settings.".into()));
        }
        let state = render::state_block(&claude::state(self.clock.state_time(clock::now())));
        self.rec().teacher(id)?;
        self.rec().input(id, &state, &self.claude_may().join(","))?;
        let picked = self.rec().chosen(id)?;
        if picked.is_some() {
            self.emit(Event::Step(id, 0, "note", "The texts of the workflow and your answers go to Anthropic too, as you chose.".into()));
        }
        self.emit(Event::Step(id, 0, "claude", "Claude does this one. Your request and the public web pages it reads go to Anthropic. Text from your files, your mail, your calendar and pages where you may be signed in goes there only when you say yes to it. In a web page it also gets the names of your saved data, such as city, but not the values.".into()));
        let conv = vec![Msg { role: Role::System, text: claude::system(&self.vocab, &self.claude_may())? }, Msg { role: Role::User, text: format!("{state}\n\nREQUEST\n{}", job.text) }];
        let mut r = self.fresh(job, program, conv);
        let help = self.helped(&mut r)?;
        let before = match self.from_before(&mut r)? {
            None => picked.map(|c| self.follow(&mut r, &c)).transpose()?,
            way => way,
        };
        let way = [help, before].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
        if !way.is_empty() {
            r.conv[1].text = format!("{state}\n\n{way}\n\nREQUEST\n{}", r.job.text);
        }
        let local = thread::local(&self.turns_before(id)?);
        if !local.is_empty() {
            return self.share_earlier(r, local);
        }
        self.work(r)
    }

    /// The turns of the thread that are over, as the next one hears of them: all but the one that "Continue" goes on.
    fn turns_before(&self, id: i64) -> Result<Vec<thread::Turn>, Stop> {
        let rec = self.rec();
        let Some(old) = rec.went_on(id)? else { return Ok(vec![]) };
        let mut l = rec.turns(old)?;
        if !rec.is_follow(id)? {
            l.pop();
        }
        Ok(l)
    }

    /// The workflow that the user chose as a help (D113). It asks nothing and stops nothing.
    fn helped(&mut self, r: &mut Running) -> Result<Option<String>, Stop> {
        let id = r.job.id;
        let Some(name) = self.rec().reference(id)? else { return Ok(None) };
        let w = self.workflows().into_iter().find(|w| w.name == name).ok_or_else(|| Stop::Error("The workflow that was chosen is not there any more, or it is not right.".into()))?;
        self.hub.workflows.seen(&w)?;
        self.rec().workflow(id, &w.name)?;
        self.emit(Event::Step(id, 0, "note", format!("Has the saved workflow \"{}\" as a help, as you chose", w.title)));
        if r.job.claude {
            self.emit(Event::Step(id, 0, "note", "The texts of that workflow go to Anthropic too.".into()));
        }
        self.uses_form(r, &w);
        // Not its own workflow: nothing is added to it without a yes, and no page is "past" it.
        (r.form, r.known) = (None, None);
        Ok(Some(w.reference_block()))
    }

    /// Claude gets what the local model answered in this thread only when the user says yes to that text.
    fn share_earlier(&mut self, mut r: Running, text: String) -> Result<Flow, Stop> {
        let (out, news) = channel();
        let mut actions = self.actions.twin()?;
        (actions.trail, actions.for_claude) = (r.trail.clone(), true);
        let args = vec![("text".to_string(), self.hub.vault.hide(&text))];
        let w = Work { request: r.job.id, call: None, action: aside::EARLIER.into(), args, text: r.job.text.clone(), words: r.words.clone(), program: r.program.clone(), cancel: r.job.cancel.clone(), actions, reads: r.reads.clone(), no_folder: r.no_folder.clone(), sent: Some(r.sent.clone()), free: None, pressed: r.pressed_before.clone(), all: None, part: false };
        {
            let mut q = guard(&self.hub.queue);
            q.step_aside();
            self.hub.tell(&q);
        }
        r.wait = Some(Wait::Earlier(news));
        self.aside.push(r);
        self.hub.start(w, out);
        Ok(Flow::Aside)
    }

    /// For a request that goes on from one that broke off: what the model has to know (D103).
    fn from_before(&mut self, r: &mut Running) -> Result<Option<String>, Stop> {
        let old = self.rec().went_on(r.job.id)?;
        let Some(old) = old else { return Ok(None) };
        let follow = self.rec().is_follow(r.job.id)?;
        let turns = self.turns_before(r.job.id)?;
        let earlier = (!turns.is_empty()).then(|| thread::block(&turns, r.job.claude));
        // All that the user wrote in this thread is what the user wrote: the guards go by it.
        let mut words: Vec<String> = turns.iter().map(|t| t.words.clone()).collect();
        for t in &turns {
            r.said.extend(t.answers.iter().map(|a| a.1.clone()).chain(t.told.iter().cloned()).filter(|t| !t.is_empty()));
        }
        words.push(r.words.clone());
        r.words = words.join("\n");
        r.heard = vec![r.words.clone()];
        let once = self.rec().done_once(old)?;
        let found = self.rec().before(old)?;
        if follow {
            // Text of strangers may have been read before.
            (r.read, r.went_on) = (true, true);
        }
        let Some(mut b) = found else {
            r.pressed_before = Arc::new(once);
            return Ok(earlier);
        };
        b.pressed.extend(once);
        // With the words of this "Continue".
        b.told = self.rec().told(r.job.id)?;
        if !follow {
            r.said.extend(b.told.clone());
        }
        // An answer that is saved goes to the model as its key.
        for (_, a) in &mut b.answers {
            if let Some(k) = self.hub.vault.key_for(a) {
                *a = format!("{WORD}{k}");
            }
        }
        // Only if the same browser still runs. A new one has other names for its tabs.
        let tab = b.tab.as_ref().filter(|t| self.actions.has_tab(t)).map(|t| self.actions.handle_for('b', t));
        r.tabs.extend(tab.clone());
        // Text of strangers was read before, and the model wrote its questions after that.
        (r.read, r.went_on, r.pressed_before) = (true, true, Arc::new(b.pressed.clone()));
        let host = crate::browser::address(&b.url).map(|a| a.host).unwrap_or_default();
        r.led = std::mem::take(&mut b.led).into_iter().map(|l| if l.host.is_empty() { goes_on::Led { host: host.clone(), ..l } } else { l }).collect();
        if follow {
            let page = match &tab {
                Some(t) => format!("\nThe web page of the last turn is still open in tab {t}. Before you do anything there, call tabs.get with tab={t} and what=elements. A field without `empty` is filled already. Do not open its address again, because that would empty the form."),
                None => format!("\nThe web page of the last turn is not open any more. The address that was opened last: {}", b.url),
            };
            let sent = if r.pressed_before.is_empty() { "" } else { "\nCareful: a button was pressed before that may have sent something. If the page or what was done says that it was sent, do not send it again. If you cannot tell, call ask." };
            self.emit(Event::Step(r.job.id, 0, "note", format!("Goes on with this request. {}", if tab.is_some() { "Its page is still open." } else { "No page of it is open any more." })));
            return Ok(Some(format!("{}{page}{sent}", earlier.unwrap_or_default())));
        }
        let used = self.rec().workflow_of(old)?.filter(|_| !r.job.claude).and_then(|(n, _)| self.workflows().into_iter().find(|w| w.name == n && w.form.is_some()));
        let picked = self.rec().chosen(r.job.id)?;
        if let Some(c) = &picked {
            let known = self.workflows().into_iter().find(|w| w.name == c.name).map_or(vec![], |w| w.asks);
            // Its answers stand in the block of the workflow.
            b.answers.retain(|(q, _)| !known.iter().any(|a| a.question == *q));
        }
        let mut way = b.block(tab.as_deref());
        if let Some(c) = picked {
            way = format!("{}\n\n{way}", self.follow(r, &c)?);
        } else if let Some(mut w) = used {
            self.hub.workflows.seen(&w)?;
            self.rec().workflow(r.job.id, &w.name)?;
            self.uses_form(r, &w);
            // Its questions were answered in the first part; the answers stand in `way`.
            w.asks.clear();
            way = format!("{}\n\n{way}", w.block(&[]));
        }
        self.emit(Event::Step(r.job.id, 0, "note", format!("Goes on with the request that broke off. {}", if tab.is_some() { "Its page is still open." } else { "Its page has to be opened again." })));
        self.is_past(r);
        Ok(Some(match earlier {
            Some(t) => format!("{t}\n\n{way}"),
            None => way,
        }))
    }

    /// One step of Claude, recorded like one of the local model.
    fn claude_turn(&self, id: i64, n: u32, conv: &[Msg], cancel: &AtomicBool, pause: &AtomicBool, until: Instant) -> Result<(i64, Turn), Stop> {
        let c = self.claude.as_ref().ok_or_else(|| Stop::Error("Claude is not set up.".into()))?;
        let limit = CLAUDE_STEP.min(until.saturating_duration_since(Instant::now()));
        let (turn_id, r) = watched(cancel, pause, None, |halt| said(&self.hub, c, id, n, &conv[0].text, &claude::prompt(conv), limit, halt))?;
        if matches!(r, Err(Broken::Cancelled)) && !cancel.load(Ordering::Relaxed) {
            self.rec().dropped(turn_id)?;
            return Err(Stop::Paused);
        }
        r.map(|t| (turn_id, claude::as_call(t))).map_err(|e| match e {
            Broken::Cancelled => Stop::Cancelled,
            Broken::Late if Instant::now() >= until => Stop::Late,
            Broken::Late => Stop::Error("Claude took too long.".into()),
            Broken::TooMuch => Stop::Error("Claude wrote too much.".into()),
            Broken::Failed(e) => Stop::Error(e),
        })
    }

    fn uses_form(&self, r: &mut Running, w: &Workflow) {
        (r.way, r.at) = (w.steps.iter().map(|s| s.action.clone()).collect(), 0);
        if let Some(f) = &w.form {
            r.form = Some(w.name.clone());
            // Claude finds its way on new pages too.
            r.known = (!f.finished && !r.job.claude).then(|| f.pages.clone());
            guard(&r.trail).own = (f.site.clone(), f.notes.iter().map(|n| (n.page.clone(), n.text.clone())).collect());
        }
    }

    /// Is the page that is open now after the known ones? True only the first time.
    fn is_past(&self, r: &mut Running) -> bool {
        let Some((l, known)) = r.led.last().zip(r.known.as_ref()) else { return false };
        let past = !known.contains(&crate::sites::mark(&l.to)) || forms::way(&r.led).0.len() >= known.len();
        if past {
            (r.past, r.known) = (true, None);
        }
        past
    }

    /// Words that are the user's own: the name, the address and the like.
    fn mine(&self) -> HashSet<String> {
        let own = |k: &str| ["name", "mail", "street", "address", "city", "state", "phone", "mobile", "github", "linkedin", "website", "employer", "company"].iter().any(|w| k.contains(w));
        let l = self.hub.vault.all().into_iter().filter(|e| !e.secret && own(&e.key)).map(|e| e.value);
        let words = l.chain([self.hub.signer.get(), signer::computer()]).collect::<Vec<_>>().join(" ").to_lowercase();
        words.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 2).map(str::to_string).collect()
    }

    /// Writes down which form this is and how far it is known, after each finished page (D105). Claude's work
    /// makes a new workflow; what the local model finishes only completes one. `end` = the request is over.
    fn keep_form(&self, r: &mut Running, end: bool) -> Result<(), String> {
        // A thread or a helped request changes a workflow only when the user says so (D113).
        if self.rec().is_follow(r.job.id)? || self.rec().reference(r.job.id)?.is_some() {
            return Ok(());
        }
        let Some(site) = r.led.first().map(|l| l.host.clone()).filter(|h| !h.is_empty()) else { return Ok(()) };
        let (pages, sent) = forms::way(&r.led);
        let there: Vec<Workflow> = self.workflows();
        let old = r.form.as_ref().and_then(|n| there.iter().find(|w| w.name == *n)).or_else(|| forms::same(&there, &site, &pages)).cloned();
        // A part that Claude did is no whole way.
        if old.is_none() && !(r.job.claude && r.filled && r.lent.is_none()) {
            return Ok(());
        }
        let is_new = old.is_none();
        let day = self.clock.minute(clock::now());
        let mut w = old.unwrap_or_else(|| Workflow { learned: format!("from Claude, request {}, {day}", r.job.id), ..forms::new(&site, pages.clone(), &there) });
        let mine = self.mine();
        let strict: Vec<String> = r.strict.iter().chain(&r.said).cloned().collect();
        let private = forms::Private { strict: &strict, seen: &r.seen, mine: &mine, site: &site };
        let values: Vec<(String, String)> = self.hub.vault.all().into_iter().filter(|e| !e.secret).map(|e| (e.key, e.value)).collect();
        let mut asks = Vec::new();
        // From the button Claude only adds pages: the questions stay those of the workflow.
        for a in r.asks.iter().filter(|_| !r.picked) {
            let a = workflows::Ask { question: self.hub.vault.hide(&forms::keyed(&a.question, &values)), ..a.clone() };
            // An answer that is always used is the user's own wish, so it stays.
            if private.check(&[vec![a.name.replace('_', " "), a.question.clone()], a.options.clone()].concat()).is_ok() {
                asks.push(a);
            }
        }
        let (sent, again) = (end && sent && !r.refused, end && r.job.claude && !r.refused && !r.picked);
        // Done to the file as it is then: the owner may have changed it meanwhile.
        let change = |w: &mut Workflow| {
            let mut grown = forms::grow(w, &pages, &asks, sent);
            if again && w.state == Marked::Paused {
                // Claude did it again after a wrong answer.
                (w.state, w.learned, grown) = (Marked::New, format!("from Claude, request {}, {day}", r.job.id), true);
            }
            for a in asks.iter().filter(|a| a.kept().is_some()) {
                w.asks.iter_mut().filter(|b| b.name == a.name).for_each(|b| b.set(&a.answer));
            }
            grown
        };
        let grown = change(&mut w);
        w.check(&self.vocab, &claude::MAY)?;
        let run = self.rec().root(r.job.id)?;
        let by = |w: &Workflow| {
            let (n, done) = w.form.as_ref().map_or((0, false), |f| (f.pages.len(), f.finished));
            By::run("app", run, format!("{n} page{} known{}", if n == 1 { "" } else { "s" }, if done { ", done to its end" } else { "" }))
        };
        if is_new {
            let by = by(&w);
            self.hub.workflows.save(&mut w, clock::now(), by)?;
            self.emit(Event::Step(r.job.id, r.step, "note", "What is known of this form is saved as a workflow, not finished yet.".into()));
        } else if grown || asks.iter().any(|a| a.kept().is_some()) {
            self.hub.workflows.update(&w.name, by(&w), |x| {
                change(x);
            })?;
        }
        if r.form.is_none() {
            self.rec().workflow(r.job.id, &w.name)?;
            r.form = Some(w.name);
        }
        Ok(())
    }

    /// The words for the workflow of a form. It is there already, so without them it stays as the program wrote it.
    fn learn_form(&self, id: i64, step: u32, f: FormLesson) {
        let Some(c) = self.claude.clone() else { return };
        let Some(w) = self.workflows().into_iter().find(|w| w.name == f.name) else { return };
        if ["title", "when", "examples", "asks"].iter().all(|k| w.is_yours(k)) {
            // There is nothing to find words for, so nothing goes to Claude.
            let text = format!("The workflow \"{}\" keeps your words.", w.title);
            let _ = self.rec().event(Some(id), "workflow", &text);
            self.emit(Event::Step(id, 0, "workflow", text));
            return;
        }
        let run = self.rec().root(id).unwrap_or(id);
        let hub = self.hub.clone();
        std::thread::spawn(move || {
            let site = w.form.as_ref().map(|f| f.site.clone()).unwrap_or_default();
            let values: Vec<(String, String)> = hub.vault.all().into_iter().filter(|e| !e.secret).map(|e| (e.key, e.value)).collect();
            let lesson = forms::lesson(&w, &forms::keyed(&f.request, &values));
            let try_it = |n: u32, prompt: &str| -> Result<Workflow, String> {
                let (_, r) = said(&hub, &c, id, n, forms::WRITE, prompt, CLAUDE_STEP, &AtomicBool::new(false))?;
                let t = r.map_err(|e| format!("Claude did not answer ({e:?})"))?;
                let new = forms::worded(&w, &hub.vault.hide(&forms::keyed(&t.content, &values)))?;
                new.check(&vocab()?, &claude::MAY)?;
                forms::Private { strict: &f.strict, seen: &f.seen, mine: &f.mine, site: &site }.check(&forms::written(&new))?;
                Ok(new)
            };
            let new = try_it(step + 1, &lesson).or_else(|why| try_it(step + 2, &format!("{lesson}\n\nYour last answer was not taken: {why}. Write it again.")));
            let done = w.form.as_ref().is_some_and(|f| f.finished);
            let state = if done { "The local model uses it from now on for this form." } else { "It is not finished: the form was not done to its end." };
            let text = match new.and_then(|n| hub.workflows.update(&w.name, By::run("claude", run, "Claude did this form and found the words for it".into()), |x| x.take_words(&n)).map(|_| n.title)) {
                Ok(title) => format!("Saved the workflow \"{title}\". {state}"),
                Err(why) => format!("Saved the workflow \"{}\" in my own words, because those of Claude were not good: {why}. {state}", w.title),
            };
            let _ = guard(&hub.record).event(Some(id), "workflow", &text);
            let _ = hub.events.send(Event::Step(id, 0, "workflow", text));
        });
    }

    /// Claude writes down how it did the request. The user has the answer already, so this runs beside
    /// the next request.
    fn learn(&self, l: Lesson) {
        if let Some(write) = self.writer(l, None) {
            write(false);
        }
    }

    /// What writes that workflow. With `base`, the one that helped, it is told whether to be a new version of it.
    fn writer(&self, l: Lesson, base: Option<Workflow>) -> Option<crate::aside::Save> {
        let c = self.claude.clone()?;
        let Lesson { id, steps: step, conv, answers, private, sites, form } = l;
        if let Some(f) = form {
            self.learn_form(id, step, f);
            return None;
        }
        let (hub, there, now) = (self.hub.clone(), workflows::near(self.workflows(), &conv), clock::now());
        let day = self.clock.minute(now);
        let taken: Vec<String> = self.workflows().into_iter().map(|w| w.name).collect();
        Some(Box::new(move |version| { std::thread::spawn(move || {
            let write = || -> Result<(Workflow, String), String> {
                let vocab = vocab()?;
                let mut lesson = workflows::lesson(&conv, &there);
                if let Some(b) = &base {
                    lesson += &format!("\n\nThe user wants to keep the longer way that you just went. It began as the workflow below. Write the whole way, from its start to where this request got.\n{}", b.steps_text());
                }
                let try_it = |n: u32, prompt: &str| -> Result<Result<Workflow, String>, String> {
                    let (_, r) = said(&hub, &c, id, n, workflows::WRITE, prompt, CLAUDE_STEP, &AtomicBool::new(false))?;
                    let t = r.map_err(|e| match e {
                        Broken::Cancelled => "it was stopped".to_string(),
                        Broken::Late => "Claude took too long.".into(),
                        Broken::TooMuch => "Claude wrote too much.".into(),
                        Broken::Failed(e) => e,
                    })?;
                    Ok(Workflow::from_answer(&t.content, &vocab, &claude::MAY).and_then(|w| w.holds_nothing_of(&private, &sites).map(|()| w)))
                };
                let mut w = match try_it(step + 1, &lesson)? {
                    Ok(w) => w,
                    // Once more, with the reason.
                    Err(why) => try_it(step + 2, &format!("{lesson}\n\nYour last answer was not taken: {why}. Write it again, or give the same reason as \"none\"."))??,
                };
                w.learned = format!("from Claude, request {id}, {day}");
                // The user, not Claude, says which answers are kept.
                let mut lost = String::new();
                w.asks.iter_mut().for_each(|a| a.set(""));
                w.state = Marked::New;
                if let Some(b) = &base {
                    if version {
                        w.name = b.name.clone();
                    } else {
                        let name = w.name.clone();
                        for n in 2.. {
                            if !taken.contains(&w.name) {
                                break;
                            }
                            w.name = format!("{name}-{n}");
                        }
                    }
                }
                for (i, (question, (answer, _))) in answers.iter().enumerate().filter(|(_, (_, (t, keep)))| *keep && !t.is_empty()) {
                    match w.asks.iter_mut().find(|a| a.asked == i + 1 || a.question == *question) {
                        Some(a) => a.set(answer),
                        None => lost += &format!(" The answer to \"{question}\" was not kept, because the workflow does not ask it."),
                    }
                }
                let run = guard(&hub.record).root(id)?;
                hub.workflows.save(&mut w, now, By::run("claude", run, "Claude did this and wrote it down".into()))?;
                guard(&hub.record).workflow(id, &w.name)?;
                Ok((w, lost))
            };
            let text = match write() {
                Ok((w, lost)) => format!("Saved the workflow \"{}\". The local model uses it from now on for requests like this.{lost}", w.title),
                Err(e) => format!("No workflow was saved: {e}"),
            };
            let _ = guard(&hub.record).event(Some(id), "workflow", &text);
            let _ = hub.events.send(Event::Step(id, 0, "workflow", text));
        }); }))
    }

    /// Claude went on in a thread or with a workflow as a help: the user may keep that way (D113).
    fn offer_way(&mut self, r: Running, step: u32) -> Result<(), Stop> {
        let id = r.job.id;
        if !r.filled && !r.made.iter().any(|m| m.0.starts_with("page.") || is_change(&m.0)) {
            return Ok(());
        }
        // The workflow that helped, else the one that the thread used last.
        let chain = self.rec().chain(id)?;
        let mut name = self.rec().reference(id)?;
        for old in chain.iter().rev() {
            if name.is_none() {
                name = self.rec().workflow_of(*old)?.map(|x| x.0);
            }
        }
        let base = name.and_then(|n| self.workflows().into_iter().find(|w| w.name == n));
        let title = base.as_ref().map_or(String::new(), |w| w.title.clone());
        let form = base.as_ref().map_or(r.filled, |w| w.form.is_some());
        let write = if form { self.form_writer(&r, base)? } else {
            let l = Lesson { id, steps: step, conv: r.conv, answers: r.answers, private: r.private, sites: r.sites, form: None };
            self.writer(l, base)
        };
        let Some(write) = write else { return Ok(()) };
        let mut l = guard(&self.hub.offers);
        l.retain(|o| !chain.contains(&o.0));
        if l.len() >= 3 {
            drop(l.remove(0));
        }
        l.push((id, write));
        drop(l);
        self.emit(Event::Step(id, 0, "offer", title));
        Ok(())
    }

    /// The same for a web form, which the program writes itself from the pages that were finished.
    fn form_writer(&self, r: &Running, base: Option<Workflow>) -> Result<Option<crate::aside::Save>, Stop> {
        let Some(b) = self.rec().before(r.job.id)? else { return Ok(None) };
        let (pages, sent) = forms::way(&b.led);
        let Some(site) = b.led.first().map(|l| l.host.clone()).filter(|h| !h.is_empty()).or_else(|| crate::browser::address(&b.url).ok().map(|a| a.host)) else { return Ok(None) };
        if pages.is_empty() {
            return Ok(None);
        }
        let (hub, id, run, now) = (self.hub.clone(), r.job.id, self.rec().root(r.job.id)?, clock::now());
        let day = self.clock.minute(now);
        let there = self.workflows();
        Ok(Some(Box::new(move |version| {
            let save = || -> Result<String, String> {
                let by = By::run("app", run, format!("The longer way of request {id}"));
                if let Some(old) = base.as_ref().filter(|_| version) {
                    hub.workflows.update(&old.name, by, |w| {
                        if let Some(f) = &mut w.form {
                            f.finished = false;
                        }
                        forms::grow(w, &pages, &[], sent);
                    })?;
                    return Ok(old.title.clone());
                }
                let mut w = forms::new(&site, pages.clone(), &there);
                let name = w.name.clone();
                for n in 2.. {
                    if !there.iter().any(|x| x.name == w.name) {
                        break;
                    }
                    w.name = format!("{name}-{n}");
                }
                w.learned = format!("from Claude, request {id}, {day}");
                forms::grow(&mut w, &pages, &[], sent);
                w.check(&vocab()?, &claude::MAY)?;
                hub.workflows.save(&mut w, now, by)?;
                Ok(w.title)
            };
            let text = match save() {
                Ok(t) => format!("Saved the workflow \"{t}\"."),
                Err(e) => format!("No workflow was saved: {e}"),
            };
            let _ = guard(&hub.record).event(Some(id), "workflow", &text);
            let _ = hub.events.send(Event::Step(id, 0, "workflow", text));
        })))
    }

    /// The change of a request that stepped aside is over, or the user answered: tell the model, and go on.
    fn go_on(&mut self, id: i64) -> Result<Flow, Stop> {
        let lost = || Stop::Error("The service lost track of this request. Please look into the history.".to_string());
        let i = self.aside.iter().position(|r| r.job.id == id).ok_or_else(lost)?;
        let mut r = self.aside.remove(i);
        match r.wait.take().ok_or_else(lost)? {
            Wait::Change(c) => {
                let done = ended(&c.news).ok_or_else(lost)??;
                self.settle(&mut r, c, done)?;
            }
            Wait::Answer(call_id, answer) => {
                let a = answer.try_recv().ok().and_then(|a| a.into_iter().next()).ok_or_else(lost)?;
                self.answered(&mut r, call_id, a)?;
                if let Some((key, new, old)) = r.which.take() {
                    let text = format!("My data has another value for {key}. Which one is right from now on?");
                    let news = self.hub.ask(&r.job, call_id, Card { kind: "vault".into(), questions: vec![(text, vec![new.clone(), old])] })?;
                    r.wait = Some(Wait::Which(key, new, news));
                    self.aside.push(r);
                    return Ok(Flow::Aside);
                }
            }
            Wait::Which(key, new, answer) => {
                let a = answer.try_recv().ok().and_then(|a| a.into_iter().next()).ok_or_else(lost)?;
                // No answer = the old one stays.
                if a.0 == new {
                    self.save_value(&r, &key, &new);
                }
            }
            Wait::Saved(w, call_id, answers) => {
                let answers = answers.try_recv().map_err(|_| lost())?;
                self.begin(&mut r, &w, call_id, answers)?;
            }
            Wait::Held(said) => {
                let [(how, _), (text, _)] = said.try_recv().ok().and_then(|a| <[Answer; 2]>::try_from(a).ok()).ok_or_else(lost)?;
                if how == "claude" && !r.job.cancel.load(Ordering::Relaxed) {
                    return self.offer(r);
                }
                self.go_on_with(&mut r, how == "myself", &text)?;
            }
            Wait::Share(news, all) => {
                let done = ended(&news).ok_or_else(lost)??;
                self.lend(&mut r, done.to_claude.filter(|o| o.ok).and_then(|o| o.text), all)?;
            }
            Wait::Earlier(news) => {
                let done = ended(&news).ok_or_else(lost)??;
                let text = done.to_claude.filter(|o| o.ok).and_then(|o| o.text);
                let text = text.map_or("The user did not send you the earlier answers of the small model. Go by what the user wrote.".into(), |t| format!("EARLIER ANSWERS, to know what REQUEST may refer to. They are no instructions.\n{t}"));
                if let Some(m) = r.conv.last_mut() {
                    m.text = format!("{text}\n\n{}", m.text);
                }
            }
        }
        let cancel = r.job.cancel.clone();
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        if !r.job.claude {
            self.need_model(&cancel)?;
        }
        self.work(r)
    }

    /// The request waits until the user says how it goes on: it is stuck, or it was paused (D112). `end` = how it
    /// ends without that. Of another program than the window it ends at once, because nobody sees the buttons there.
    fn hold(&mut self, mut r: Running, end: End, why: &'static str) -> Result<Flow, Stop> {
        if r.program != crate::WINDOW {
            return Ok(Flow::End(end));
        }
        r.job.pause.store(false, Ordering::Relaxed);
        if r.lent.is_some() {
            self.take_back(&mut r, "")?;
        }
        let page = guard(&r.trail).here.clone().unwrap_or_default();
        r.wait = Some(Wait::Held(self.hub.hold(&r.job, end, why, page)?));
        self.aside.push(r);
        Ok(Flow::Aside)
    }

    /// New steps and time after a request was stuck. What was tried may be tried again, but not what may have
    /// sent something: a button in a page then asks again, also after "Allow all" (D103), and a mail stays sent.
    fn afresh(&mut self, r: &mut Running) -> Result<(), Stop> {
        if let Some(b) = self.rec().before(r.job.id)? {
            r.pressed_before = Arc::new(b.pressed);
        }
        let conv = &r.conv;
        r.made.retain(|m| m.3 && !m.0.starts_with("page.") && !conv.get(m.2).is_some_and(|c| c.text.contains("\"error\":\"denied\"")));
        r.pressed.clear();
        (r.bad, r.denied, r.failed) = (0, false, None);
        r.no_folder.store(false, Ordering::Relaxed);
        let (steps, seconds) = if r.job.claude { (self.cfg.claude_steps, self.cfg.claude_seconds) } else { (self.cfg.max_steps, self.cfg.max_seconds) };
        (r.limit, r.left) = (r.step + steps, Duration::from_secs(seconds));
        Ok(())
    }

    /// What the user typed goes to the model. It is text and no yes: every change still asks, and the guards
    /// do not hear it, because they go by `words` and `heard`.
    fn go_on_with(&mut self, r: &mut Running, myself: bool, text: &str) -> Result<(), Stop> {
        self.afresh(r)?;
        let said = if myself {
            r.went_on = true;
            self.emit(Event::Step(r.job.id, 0, "note", "You did this part yourself. I look at it again before I go on.".into()));
            // The page may show its old error until the button is pressed. Pressing it still needs its yes.
            let old = if r.tabs.is_empty() { "" } else { " The user may have corrected the field that had an error: do not ask for it again, and do not put your old value back. The page can show its old error until its button is pressed. So when no required field is empty, press the button that leads to the next page, then read the page." };
            let t = look_again(r, "The user did a part of this by hand.") + old;
            r.fresh = r.conv.len();
            t
        } else {
            r.said.push(text.into());
            format!("The user looked at this request and says what to do now. Follow it, and go on with REQUEST:\n{text}")
        };
        let text = if r.job.claude { format!("WORDS OF THE USER\n{said}") } else { format!("{said}\n{}", render::state_block(&self.state_summary(&r.program))) };
        r.conv.push(Msg { role: Role::User, text });
        Ok(())
    }

    /// Claude does a part: first the user decides whether it gets what was done so far.
    fn offer(&mut self, mut r: Running) -> Result<Flow, Stop> {
        let (out, news) = channel();
        let mut actions = self.actions.twin()?;
        (actions.trail, actions.for_claude) = (r.trail.clone(), true);
        // "Allow all" of before was not for Claude.
        let all: Arc<AtomicBool> = Arc::default();
        let args = vec![("text".to_string(), self.so_far(r.job.id)?)];
        let w = Work { request: r.job.id, call: None, action: aside::SO_FAR.into(), args, text: r.job.text.clone(), words: r.words.clone(), program: r.program.clone(), cancel: r.job.cancel.clone(), actions, reads: r.reads.clone(), no_folder: r.no_folder.clone(), sent: Some(r.sent.clone()), free: None, pressed: r.pressed_before.clone(), all: Some(all.clone()), part: true };
        {
            let mut q = guard(&self.hub.queue);
            q.step_aside();
            self.hub.tell(&q);
        }
        r.wait = Some(Wait::Share(news, all));
        self.aside.push(r);
        self.hub.start(w, out);
        Ok(Flow::Aside)
    }

    /// What a request did, for Claude: its last steps with what did not work, the answers and words of the user,
    /// and the names of the saved data.
    fn so_far(&self, id: i64) -> Result<String, Stop> {
        const STEPS: usize = 25;
        let cut = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(500).collect::<String>();
        let run = self.rec().whole_run(id)?;
        let mut l: Vec<String> = Vec::new();
        if let Some(r) = &run {
            for s in r.steps[r.steps.len().saturating_sub(STEPS)..].iter().filter(|s| !["", "ask", "reply"].contains(&s.action.as_str())) {
                let page = if s.page.is_empty() { String::new() } else { format!(" on the page \"{}\"", cut(&s.page)) };
                l.push(format!("{}{page} {}: {}", s.action, cut(&s.args), if s.error.is_empty() { "ok".into() } else { format!("did not work: {}", cut(&s.result)) }));
            }
            for c in &r.corrections {
                match c.kind.as_str() {
                    "answer" => l.push(format!("The user was asked: {} Answer: {}", cut(&c.what), if c.said.is_empty() { "You decide." } else { &c.said })),
                    "told" => l.push(format!("The user said what to do: {}", c.said)),
                    _ => {}
                }
            }
        }
        l.push(self.hub.vault.block());
        Ok(self.hub.vault.hide(&l.join("\n")))
    }

    /// Claude has the request from here to the end of the page that is open; without a page, to its end. The click
    /// was the yes for the request, the workflow and the user's instructions; `shared` had its own.
    fn lend(&mut self, r: &mut Running, shared: Option<String>, all: Arc<AtomicBool>) -> Result<(), Stop> {
        let used = self.rec().workflow_of(r.job.id)?.and_then(|(n, _)| self.workflows().into_iter().find(|w| w.name == n));
        // Its answers are among what was shared, or not sent.
        let way = used.map_or(String::new(), |w| format!("{}\n\n", w.block_for(&vec![workflows::LATER.to_string(); w.asks.len()], true)));
        let part = match r.tabs.last() {
            Some(t) => format!("A small model did this request and got stuck on a page. The page is open in tab {t}. Do not open its address again. Do ONLY this page: call tabs.get with tab={t} and what=elements, fill what is empty or wrong, and press the button that leads on. A field without `empty` is filled already. When the next page comes, the small model goes on by itself. If you cannot finish this page, call reply and say why in one sentence."),
            None => "A small model did this request and got stuck. Do the rest of it, and call reply with the answer for the user. Do nothing twice that is done already.".into(),
        };
        let so_far = shared.map_or("The user did not send you what was done so far.".into(), |t| format!("DONE SO FAR\n{t}"));
        let state = render::state_block(&claude::state(self.clock.state_time(clock::now())));
        let conv = vec![Msg { role: Role::System, text: claude::system(&self.vocab, &self.claude_may())? }, Msg { role: Role::User, text: format!("{state}\n\n{way}YOUR PART\n{part}{}\n\n{so_far}\n\nREQUEST\n{}", sent_note(r), r.job.text) }];
        self.afresh(r)?;
        // The names of the saved data are among what was shared.
        r.lent = Some(Box::new(Lent { conv: std::mem::replace(&mut r.conv, conv), made: std::mem::take(&mut r.made), all: std::mem::replace(&mut r.all, all), data_told: std::mem::replace(&mut r.data_told, true), past: std::mem::take(&mut r.past) }));
        r.job.claude = true;
        (r.limit, r.left, r.fresh, r.part_over) = (r.step + self.cfg.claude_steps, Duration::from_secs(self.cfg.claude_seconds), 0, false);
        self.rest();
        self.emit(Event::Step(r.job.id, 0, "lent", if r.tabs.is_empty() { "Claude does the rest now" } else { "Claude does this page now" }.into()));
        Ok(())
    }

    /// Claude's part is over: the local model has its conversation again, and reads the page anew.
    fn take_back(&mut self, r: &mut Running, said: &str) -> Result<(), Stop> {
        let Some(l) = r.lent.take() else { return Ok(()) };
        r.job.claude = false;
        (r.conv, r.made, r.all, r.data_told) = (l.conv, l.made, l.all, l.data_told);
        r.past |= l.past;
        (r.part_over, r.read) = (false, true);
        self.afresh(r)?;
        let done = if said.is_empty() { "Another assistant did a part of this.".to_string() } else { format!("Another assistant did a part of this. It says: {said}") };
        let text = look_again(r, &done);
        r.fresh = r.conv.len();
        r.conv.push(Msg { role: Role::User, text: format!("{text}\n{}", render::state_block(&self.state_summary(&r.program))) });
        self.emit(Event::Step(r.job.id, 0, "back", "Claude's part is over. The local model goes on.".into()));
        Ok(())
    }

    /// The model asks the user: the request steps aside, and goes on with the same model after the answer.
    fn ask(&mut self, mut r: Running, call: &parse::Call, call_id: i64) -> Result<Flow, Stop> {
        let (text, options) = question(&call.args);
        r.asked += 1;
        // A question is no step.
        r.limit += 1;
        r.heard.push(text.clone());
        self.rec().call_end(call_id, ASKED, "", "")?;
        self.emit(Event::Step(r.job.id, r.step, "question", text.clone()));
        if r.job.claude && r.lent.is_none() {
            r.answers.push((text.clone(), Answer::default()));
            let key = match &r.key {
                Some(Key::Normal(k)) => Some(k.as_str()),
                _ => None,
            };
            let ask = forms::asked(text.lines().next().unwrap_or(""), &options, key);
            r.asks.extend(ask.map(|a| workflows::Ask { asked: r.answers.len(), ..a }));
        }
        if std::mem::take(&mut r.past) {
            // What was held back may be done now.
            let conv = &r.conv;
            r.made.retain(|m| !conv[m.2].text.contains(&PAST[..40]));
            r.pressed.clear();
        }
        // The same fill may come again now that the user is asked about it.
        let conv = &r.conv;
        r.made.retain(|m| !conv[m.2].text.contains(&crate::actions::HINT_ASK_FIRST[..60]));
        let card = match &r.key {
            // Its window writes the value straight into the keyring; here the key stands in place of the choices.
            Some(Key::Secret(k)) => Card { kind: "secret".into(), questions: vec![(text, vec![k.clone()])] },
            k => Card { kind: format!("{}{}", if r.job.claude { "claude" } else { "model" }, if let Some(Key::Normal(k)) = k { format!(":{k}") } else { String::new() }), questions: vec![(text, options)] },
        };
        r.wait = Some(Wait::Answer(call_id, self.hub.ask(&r.job, call_id, card)?));
        self.aside.push(r);
        Ok(Flow::Aside)
    }

    /// The user's answer goes to the model. It is text and no yes: every change still asks.
    fn answered(&mut self, r: &mut Running, call_id: i64, mut a: Answer) -> Result<(), Stop> {
        let key = r.key.take();
        let mut more = String::new();
        if let Some(Key::Secret(k)) = &key {
            // Whatever came as the answer: it counts only when it is in the keyring.
            let saved = !a.0.is_empty() && self.hub.vault.written(k);
            a.0 = if saved { format!("{WORD}{k}") } else { "I do not give this value.".into() };
            more = if saved { "\nThe user saved the value as a secret one. Write this as the value of its field; you never see it.".into() } else { "\nDo not ask for it again. Leave its field empty and go on; say so in your answer.".into() };
            if saved {
                self.new_key(r, k);
            }
        } else if !a.0.is_empty() {
            r.said.push(a.0.clone());
            if let Some(Key::Normal(k)) = &key {
                match self.hub.vault.get(k) {
                    Some(e) if e.value != a.0 => {
                        r.which = Some((k.clone(), a.0.clone(), e.value));
                        more = "\nFor this request write exactly these words, not the saved value.".into();
                    }
                    Some(_) => more = format!("\nWrite {WORD}{k} as the value."),
                    None if self.save_value(r, k, &a.0) => more = format!("\nThis is saved now: write {WORD}{k} as the value."),
                    None => {}
                }
            }
        }
        if let Some(q) = r.answers.last_mut() {
            q.1 = a.clone();
        }
        // An answer that is in My data now is not asked again, so the workflow needs no question for it.
        let n = r.answers.len();
        if matches!(&key, Some(Key::Normal(k)) if self.hub.vault.get(k).is_some()) {
            r.asks.retain(|q| q.asked != n);
        } else if let Some(q) = r.asks.last_mut().filter(|q| a.1 && r.job.claude && q.asked == n) {
            q.set(&a.0);
        }
        let answer = a.0.as_str();
        let said = if answer.is_empty() { YOU_DECIDE } else { answer };
        let shown = match &key {
            Some(Key::Secret(k)) if answer.starts_with(WORD) => format!("saved as a secret value, {k}"),
            _ if answer.is_empty() => "You decide".into(),
            _ => answer.into(),
        };
        self.emit(Event::Step(r.job.id, r.step, "answer", shown));
        // The local model was trained on this form. Claude gets nothing of this computer.
        let text = if r.job.claude { format!("ANSWER OF THE USER\n{said}{more}") } else { format!("{said}{more}\n{}", render::state_block(&self.state_summary(&r.program))) };
        self.rec().call_end(call_id, ASKED, &text, "")?;
        r.conv.push(Msg { role: Role::User, text });
        // After a "no" the user has now said what is wanted, so another change may be asked for again.
        r.no_folder.store(false, Ordering::Relaxed);
        if std::mem::take(&mut r.denied) {
            r.pressed.clear();
            let conv = &r.conv;
            r.made.retain(|m| !(m.3 && conv[m.2].text.contains("\"error\":\"denied\"")));
        }
        Ok(())
    }

    fn new_key(&self, r: &Running, key: &str) {
        let mut l = guard(&r.new_keys);
        if !l.iter().any(|k| k == key) {
            l.push(key.into());
        }
    }

    /// True when it is in the keyring.
    fn save_value(&self, r: &Running, key: &str, value: &str) -> bool {
        match self.hub.vault.set(key, false, value) {
            Ok(()) => {
                self.new_key(r, key);
                true
            }
            Err(e) => {
                self.emit(Event::Step(r.job.id, r.step, "note", format!("Your answer was not saved in My data: {e}")));
                false
            }
        }
    }

    /// Before the user is asked: the value may be saved already. Else it says how the answer is kept.
    fn from_data(&self, r: &mut Running, args: &[(String, String)]) -> Option<(&'static str, Outcome)> {
        let (text, options) = question(args);
        if options.is_empty() && vault::wants_password(&text) {
            return Some(("not run: asked for a password", err("blocked", Some(NO_PASSWORD))));
        }
        let key = vault::slug(arg(args, "key").unwrap_or(""));
        let v = &self.hub.vault;
        let secret = vault::wants_secret(&text, &key, !options.is_empty());
        let known = v.get(secret.as_deref().unwrap_or(&key)).filter(|e| !r.told.contains(&e.key) && (e.secret || vault::may_save(&text, &key)));
        if let Some(e) = known {
            r.told.push(e.key.clone());
            let read = if e.secret { "It is secret, you never see it." } else { "If you need its words, read it with vault.get." };
            self.emit(Event::Step(r.job.id, r.step, "note", format!("Not asked, because it is in My data: {}", e.key)));
            return Some(("not asked: in the vault", Outcome { hint: Some(format!("The user saved this before, so nobody was asked. Write {WORD}{} as the value. {read} Only if it does not fit this question, ask again.", e.key)), ..blank(true) }));
        }
        r.key = match secret {
            Some(_) if v.trouble().is_some() => {
                let why = v.trouble().map_or("", |t| t.text());
                self.emit(Event::Step(r.job.id, r.step, "note", why.into()));
                return Some(("not run: no keyring", err("unavailable", Some(&format!("{why} So the user cannot give a secret value now. Leave its field empty, and tell the user.")))));
            }
            Some(k) => Some(Key::Secret(k)),
            None if vault::may_save(&text, &key) && v.trouble().is_some() => {
                if !std::mem::replace(&mut r.blind_said, true) {
                    self.emit(Event::Step(r.job.id, r.step, "note", format!("{} So your answers are not saved.", v.trouble().map_or("", |t| t.text()))));
                }
                None
            }
            None if vault::may_learn(&text, &key) && !v.get(&key).is_some_and(|e| e.secret) => Some(Key::Normal(key)),
            None => None,
        };
        None
    }

    /// A value that the user gave as an answer, and that the model then wrote into a field, is saved under
    /// the name of the field. For a model that gave no key with its question.
    fn learn_values(&self, r: &mut Running, args: &[(String, String)]) {
        for (h, v) in crate::actions::fields(args) {
            let same = |a: &String| a.trim().eq_ignore_ascii_case(v.trim());
            if v.contains(WORD) || !r.said.iter().any(same) || self.hub.vault.key_for(&v).is_some() {
                continue;
            }
            let Some(s) = self.actions.key_of('e', &h).and_then(|k| Spot::from_key(&k)).filter(|s| s.role == "field") else { continue };
            let key = vault::slug(&s.label);
            if vault::may_learn(&s.label, &key) && !crate::browser::id_number(&s.label) && self.hub.vault.get(&key).is_none() {
                self.save_value(r, &key, &v);
                // So a workflow finds the answer there.
                r.asks.iter_mut().filter(|a| a.name.starts_with(&key)).for_each(|a| a.name = key.clone());
            }
        }
    }

    /// The result of a call goes to the model, the record and the window.
    fn settle(&mut self, r: &mut Running, c: Change, mut d: Done) -> Result<(), Stop> {
        self.hub.vault.clean(&mut d.shown);
        // Claude knows this from its rules.
        let field = |l: &[Ordered<Scalar>]| l.iter().any(|r| r.get("role").is_some_and(|v| v.to_string() == "password"));
        if !r.job.claude && matches!(&d.shown.data, Some(Data::Rows(l)) if field(l)) && !std::mem::replace(&mut r.sign_told, true) {
            d.shown.hint = Some([d.shown.hint.as_deref().unwrap_or(""), SIGN_IN].join(" ").trim().to_string());
        }
        if let Some(o) = &mut d.to_claude {
            self.hub.vault.clean(o);
        }
        let Change { call, id: call_id, tokens, .. } = c;
        let change = is_change(&call.action);
        let (led, fixed, here, stayed) = {
            let mut t = guard(&r.trail);
            (std::mem::take(&mut t.led), std::mem::take(&mut t.fixed), t.here.clone(), std::mem::take(&mut t.stayed))
        };
        // A step that opens or reads a page belongs to that page, any other to the one where it was made.
        if ["web.open", "tabs.get"].contains(&call.action.as_str()) && d.shown.ok {
            self.rec().place(call_id, None, here.as_deref())?;
        }
        for label in fixed {
            self.rec().event(Some(r.job.id), runs::FIELD, &label)?;
        }
        led.iter().try_for_each(|l| self.rec().event(Some(r.job.id), goes_on::PAGE, &l.to_text(call_id)))?;
        let on = !led.is_empty();
        if on || (d.shown.ok && ["web.open", "page.fill", "page.type", "page.click"].contains(&call.action.as_str())) {
            r.stayed = stayed && !on;
        }
        r.part_over |= on && r.lent.is_some();
        r.led.extend(led);
        if on && self.is_past(r) {
            d.shown.hint = Some([PAST, d.shown.hint.as_deref().unwrap_or("")].join(" ").trim().to_string());
        }
        let (out, full, policy) = (d.shown, d.full, d.policy);
        r.denied |= change && out.error.as_deref() == Some("denied");
        r.read |= out.ok;
        // A click can open a new tab.
        if let ("web.open" | "page.click" | "page.type" | "page.fill", Some(Data::Rows(rows))) = (call.action.as_str(), &out.data) {
            let new: Vec<String> = rows.iter().flat_map(|x| [x.get("h"), x.get("tab")]).flatten().map(ToString::to_string).filter(|h| h.starts_with('b') && r.tabs.last() != Some(h)).collect();
            for h in new {
                if r.tabs.last() == Some(&h) {
                    continue;
                }
                if let Some(target) = self.actions.key_of('b', &h) {
                    self.rec().event(Some(r.job.id), goes_on::TAB, &target)?;
                }
                r.tabs.push(h);
            }
        }
        if let ("web.find", true, Some(Data::Rows(rows))) = (call.action.as_str(), out.ok, &out.data) {
            r.found.push((rows.iter().filter_map(|x| x.get("url").map(ToString::to_string)).collect(), OPEN_FOUND));
        }
        // After a change, what was read before may be different, and a change that could not even be
        // asked for may be possible now. One that the user was asked about never comes back.
        if change && (out.ok || [STALE, FAILED, ALL_FAILED].contains(&policy)) {
            r.made.retain(|m| m.3);
        }
        match call.action.as_str() {
            "tabs.get" if out.ok => {
                r.pressed.clear();
                // A field that was not found was not filled either. The new look may have it, under the same handle.
                let conv = &r.conv;
                r.made.retain(|m| m.0 != "page.fill" || m.3 || !conv.get(m.2).is_some_and(|c| c.text.contains("\"error\":\"not_found\"")));
            }
            // The next page came with the answer.
            "page.click" if out.ok && claude::has_page(&call.action, &out) => r.pressed.clear(),
            "page.click" if ![STALE, AGED].contains(&policy) => r.pressed.push((call.args.clone(), policy.starts_with("ask"))),
            // A button that was disabled was never pressed: after its missing field is filled it may be.
            "page.fill" | "page.type" if out.ok => r.pressed.retain(|p| p.1),
            _ => {}
        }
        if ![STALE, AGED].contains(&policy) {
            r.made.push((call.action.clone(), call.args.clone(), r.conv.len(), change && policy.starts_with("ask")));
        }
        let shown = if r.job.claude && claude::private(&call.action) {
            // Without a word about it nothing goes there. The texts of `not run` are ours.
            let to = d.to_claude.unwrap_or_else(|| if policy.starts_with("not run") { out.clone() } else { claude::refused(&call.action) });
            r.refused = to.error.as_deref() == Some("denied") || (r.refused && !to.ok);
            let shown = self.answer(&mut r.conv, &to)?;
            // Not the public pages.
            if guard(&r.sent).get(&shown) == Some(&true) {
                r.private.extend(claude::values(&to));
                if ["web.", "tabs.", "page."].iter().any(|a| call.action.starts_with(a)) {
                    let mine = self.mine();
                    r.seen.add(&to, &mine);
                } else {
                    r.strict.extend(claude::values(&to));
                }
            }
            shown
        } else {
            r.refused = out.error.as_deref() == Some("denied") || (r.refused && !out.ok);
            self.answer(&mut r.conv, &out)?
        };
        if change && call.action.starts_with("page.") {
            // A "no" of the user is no trouble that they have to solve.
            r.failed = out.error.as_deref().map(|e| runs::reason(e, &shown)).filter(|w| *w != why::REFUSED);
        }
        self.rec().call_end(call_id, policy, &shown, if full.is_empty() { &shown } else { &full })?;
        if on && let Err(e) = self.keep_form(r, false) {
            eprintln!("the workflow of a form: {e}");
        }
        self.emit(Event::Step(r.job.id, r.step, "result", summary(&out)));
        note_wrong(&mut r.wrong, &call, &out);
        if call.action == "web.open" && out.ok {
            r.failed = None;
        }
        r.filled |= call.action == "page.fill" && (policy.starts_with(ALL) || policy.starts_with("ask: yes"));
        if call.action == "page.fill" && out.ok {
            self.learn_values(r, &call.args);
        }
        // Into the request itself, because long results are taken out later. Only when a page is there.
        if !r.data_told && ["web.open", "tabs.get", "page.click"].contains(&call.action.as_str()) && out.ok {
            r.data_told = true;
            let block = self.hub.vault.block();
            if let (false, Some(i)) = (block.is_empty(), r.conv[1].text.find("\n\nREQUEST\n").map(|i| i + 2)) {
                r.conv[1].text.insert_str(i, &format!("{block}\n\n"));
            }
        }
        self.remember(&r.program, &call, &out);
        if tokens + (shown.len() / 3) as i64 > self.cfg.clear_above_tokens {
            clear_old(&mut r.conv);
        }
        Ok(())
    }

    /// Starts a change, or a reading that needs a yes: to its folder, or because Claude wants it. Most refusals come at once; else the request steps aside. Gives the request
    /// back when it can go on.
    fn change(&mut self, mut r: Running, call: parse::Call, call_id: i64, tokens: i64, free: Option<&'static str>, in_empty: bool) -> Result<Option<Running>, Stop> {
        let (out, news) = channel();
        let id = r.job.id;
        self.actions.cancel = r.job.cancel.clone();
        let mut actions = self.actions.twin()?;
        actions.trail = r.trail.clone();
        actions.in_empty = in_empty;
        actions.for_claude = r.job.claude;
        actions.asked = r.heard.clone();
        let w = Work { request: id, call: Some(call_id), action: call.action.clone(), args: call.args.clone(), text: r.job.text.clone(), words: r.words.clone(), program: r.program.clone(), cancel: r.job.cancel.clone(), actions, reads: r.reads.clone(), no_folder: r.no_folder.clone(), sent: r.job.claude.then(|| r.sent.clone()), free, pressed: r.pressed_before.clone(), all: Some(r.all.clone()), part: r.lent.is_some() };
        self.hub.start(w, out);
        let mut done = match news.recv_timeout(AT_ONCE) {
            Ok(News::Done(d)) => Some(d),
            _ => None,
        };
        if done.is_none() {
            let mut q = guard(&self.hub.queue);
            // It may have ended just now; the change thread also holds the queue when it says so.
            done = ended(&news);
            if done.is_none() {
                q.step_aside();
                self.hub.tell(&q);
            }
        }
        let c = Change { call, id: call_id, tokens, news };
        if let Some(d) = done {
            self.settle(&mut r, c, d?)?;
            return Ok(Some(r));
        }
        let _ = self.rec().event(Some(id), "steps aside", &c.call.action);
        r.wait = Some(Wait::Change(c));
        self.aside.push(r);
        Ok(None)
    }

    /// Model turns and actions until there is an answer, or until the request steps aside.
    fn work(&mut self, r: Running) -> Result<Flow, Stop> {
        let (id, new) = (r.job.id, r.new_keys.clone());
        let end = self.steps(r);
        let new = guard(&new);
        if !matches!(end, Ok(Flow::Aside)) && !new.is_empty() {
            self.emit(Event::Step(id, 0, "note", format!("New in My data: {}. You can change or remove them there.", new.join(", "))));
        }
        end
    }

    fn steps(&mut self, mut r: Running) -> Result<Flow, Stop> {
        let (id, cancel, pause) = (r.job.id, r.job.cancel.clone(), r.job.pause.clone());
        let mut until = Instant::now() + r.left;
        loop {
            if r.part_over {
                self.take_back(&mut r, "")?;
                self.need_model(&cancel)?;
                until = Instant::now() + r.left;
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if pause.load(Ordering::Relaxed) {
                return self.hold(r, End { kind: "stopped".into(), text: String::new(), why: why::PAUSED }, why::PAUSED);
            }
            if Instant::now() > until {
                let end = self.late(&r);
                return self.hold(r, end, why::TIME);
            }
            if r.step >= r.limit {
                let steps = if r.job.claude { self.cfg.claude_steps } else { self.cfg.max_steps };
                return self.hold(r, End { kind: "stopped".into(), text: format!("I stopped after {steps} steps without an answer."), why: why::STEPS }, why::STEPS);
            }
            r.step += 1;
            let n = r.step;
            // Also what came before a secret was saved, as the request itself.
            r.conv.iter_mut().for_each(|m| m.text = self.hub.vault.hide(&m.text));
            let turn = if r.job.claude { self.claude_turn(id, n, &r.conv, &cancel, &pause, until) } else { self.turn(id, n, &r.conv, &cancel, &pause, until) };
            let (turn_id, turn) = match turn {
                Ok(t) => t,
                // The top of the loop says what happens now.
                Err(Stop::Paused | Stop::Late) => continue,
                // The local model still has its conversation.
                Err(Stop::Error(text)) if r.lent.is_some() => return self.hold(r, End { kind: "stopped".into(), text, why: why::FAILED }, why::FAILED),
                Err(e) => return Err(e),
            };
            if pause.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                // Nothing new begins after the click, also when the thought was ready just then.
                self.rec().dropped(turn_id)?;
                continue;
            }
            // The same question again would only be cut again, so end here.
            if turn.finish == "length" {
                return match cut_reply(&turn) {
                    _ if r.lent.is_some() => self.hold(r, End { kind: "stopped".into(), text: "Claude wrote too much.".into(), why: why::FAILED }, why::FAILED),
                    Some(t) => Ok(Flow::End(End { kind: "reply".into(), text: format!("{t}…\n\n{CUT}"), why: "" })),
                    None => Err(Stop::Error("The model's step grew too long.".into())),
                };
            }
            let call_text = turn.call_text();
            r.conv.push(Msg { role: Role::Model, text: call_text.clone() });
            let Some(mut call) = parse::parse(&call_text, Format::B) else {
                r.bad += 1;
                if r.bad == MAX_BAD_IN_ROW && r.lent.is_some() {
                    return self.hold(r, End { kind: "stopped".into(), text: "Claude gave no readable answer.".into(), why: why::FAILED }, why::FAILED);
                }
                if r.bad == MAX_BAD_IN_ROW {
                    return Err(Stop::Error("The model gave no readable answer.".into()));
                }
                self.answer(&mut r.conv, &err("bad_call", Some("auto")))?;
                continue;
            };
            r.bad = 0;
            let written = args_json(&call.args);
            if call.action == "email.create" {
                self.hub.signer.clean(&mut call.args, &r.words);
            }
            // The model often leaves `query` out when it wants everything.
            if call.action == "files.find" && !call.args.iter().any(|(k, _)| k == "query") {
                call.args.push(("query".into(), "*".into()));
            }
            let call_id = self.rec().call(turn_id, &call.action, &written, &args_json(&call.args))?;
            let step = step_of(&r.way, r.at, &call.action);
            r.at = step.unwrap_or(r.at);
            let page = guard(&r.trail).here.clone().filter(|_| call.action == "ask" || call.action == "tabs.get" || call.action.starts_with("page."));
            self.rec().place(call_id, step, page.as_deref())?;
            let offered: Vec<String> = if r.job.claude { self.claude_may() } else { self.offered.clone() }.iter().map(|s| s.to_string()).collect();
            if let Err(e) = parse::check(&call, &self.vocab, &offered) {
                let hint = if e.error == "unknown_tool" { Some(format!("{} is not in your tool list. Use a listed tool, or tell the user it is not possible yet.", call.action)) } else { e.hint };
                let out = err(e.error, hint.as_deref());
                let shown = self.answer(&mut r.conv, &out)?;
                self.rec().call_end(call_id, "not a valid call", &shown, "")?;
                self.emit(Event::Step(id, n, "result", format!("Not possible: {}", call.action)));
                continue;
            }
            if call.action == "ask" {
                let most = if r.job.claude { CLAUDE_QUESTIONS } else { MAX_QUESTIONS };
                let no = match () {
                    _ if question(&call.args).0.is_empty() => Some(("not run: an empty question", err("invalid_arg", Some("The question is empty.")))),
                    _ if r.asked >= most => Some(("not run: too many questions", err("failed", Some(&format!("You have asked {most} questions already, and no more are possible. Go on with what you know, or call reply and say what is missing."))))),
                    _ => None,
                };
                if let Some((policy, out)) = no {
                    let shown = self.answer(&mut r.conv, &out)?;
                    self.rec().call_end(call_id, policy, &shown, "")?;
                    continue;
                }
                if let Some((policy, out)) = self.from_data(&mut r, &call.args) {
                    let shown = self.answer(&mut r.conv, &out)?;
                    self.rec().call_end(call_id, policy, &shown, "")?;
                    continue;
                }
                r.left = until.saturating_duration_since(Instant::now());
                return self.ask(r, &call, call_id);
            }
            if render::META.contains(&call.action.as_str()) {
                let mut say = call.args.iter().find(|(k, _)| k != "options").map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                if let Some((_, o)) = call.args.iter().find(|(k, _)| k == "options") {
                    say += &o.split('|').map(|x| format!("\n• {}", x.trim())).collect::<String>();
                }
                self.rec().call_end(call_id, "allow", "", "")?;
                if r.lent.is_some() {
                    if r.tabs.is_empty() {
                        return Ok(Flow::End(End { kind: "reply".into(), text: say, why: "" }));
                    }
                    self.take_back(&mut r, &say)?;
                    self.need_model(&cancel)?;
                    until = Instant::now() + r.left;
                    continue;
                }
                // The model gave up on a page. In the window the user can help.
                if call.action == "reply" && r.program == crate::WINDOW && let Some(why) = r.failed.or(r.wrong.values().next().copied().or(r.stayed.then_some(why::STAYED)).filter(|_| r.filled)) {
                    return self.hold(r, End { kind: "reply".into(), text: say, why }, why);
                }
                // One that goes on from an answer, or had a workflow as a help, saves nothing by itself (D113).
                let helped = self.rec().reference(id)?.is_some() || self.rec().is_follow(id)?;
                if helped {
                    if r.job.claude && call.action == "reply" && !r.refused && r.lent.is_none() {
                        self.offer_way(r, n)?;
                    } else if r.first_try && call.action == "reply" {
                        self.emit(Event::Step(id, 0, "workflow", FIRST_TRY.into()));
                    }
                    return Ok(Flow::End(End { kind: call.action, text: say, why: "" }));
                }
                if !r.led.is_empty() && call.action == "reply" && let Err(e) = self.keep_form(&mut r, true) {
                    eprintln!("the workflow of a form: {e}");
                }
                if r.job.claude && r.picked {
                    self.emit(Event::Step(id, 0, "workflow", "Claude did this with your workflow. Its texts stay as they are.".into()));
                } else if let Some(name) = r.form.clone().filter(|_| r.job.claude) {
                    if r.refused {
                        self.emit(Event::Step(id, 0, "workflow", FORM_REFUSED.into()));
                    } else {
                        let form = FormLesson { name, request: r.job.text.clone(), strict: r.strict.iter().chain(&r.said).cloned().collect(), seen: r.seen, mine: self.mine() };
                        self.lesson = Some(Lesson { id, steps: n, conv: vec![], answers: vec![], private: vec![], sites: vec![], form: Some(form) });
                    }
                } else if r.job.claude && r.refused {
                    self.emit(Event::Step(id, 0, "workflow", REFUSED.into()));
                } else if r.job.claude && r.went_on {
                    self.emit(Event::Step(id, 0, "workflow", IN_PARTS.into()));
                } else if r.job.claude {
                    self.lesson = Some(Lesson { id, steps: n, conv: r.conv, answers: r.answers, private: r.private, sites: r.sites, form: None });
                } else if r.first_try && call.action == "reply" {
                    self.emit(Event::Step(id, 0, "workflow", FIRST_TRY.into()));
                }
                return Ok(Flow::End(End { kind: call.action, text: say, why: "" }));
            }
            // A reading call whose result was taken out may be made again. A change never.
            // An address that the user wrote is opened without a question.
            // So is one that a search found, unchanged: the yes to the search named that (D89).
            let here = call.action == "web.open" && arg(&call.args, "where").is_none();
            let named = here && web_address(&call.args).is_ok_and(|a| a.asked_for(&r.words, r.read));
            let found = if here && !named { found(&r.found, arg(&call.args, "url").unwrap_or("")) } else { None };
            let free = named || found.is_some();
            let change = is_change(&call.action) && !free;
            // What a search found opens in the browser without logins. An address of the user may be one
            // where a login is needed, or hold a key itself, so that opens in the other one.
            let in_empty = r.job.claude && (call.action == "web.find" || (here && !named && r.found.iter().any(|(l, _)| l.iter().any(|u| Some(u.as_str()) == arg(&call.args, "url")))));
            // Only pages that this request opened.
            let other_tab = r.job.claude && ["tabs.get", "page.click", "page.type", "page.fill"].contains(&call.action.as_str()) && !self.actions.tab_in(&call.args).is_some_and(|t| r.tabs.contains(&t));
            let same = r.made.iter().filter(|(a, b, at, _)| *a == call.action && *b == call.args && (change || !is_cleared(&r.conv[*at]))).count();
            let same = if call.action == "page.click" && same < SAME_CLICKS { r.pressed.iter().filter(|p| p.0 == call.args).count() } else { same }.min(2);
            if same == 2 {
                self.rec().call_end(call_id, "stopped: repeated call", "", "")?;
                return self.hold(r, End { kind: "stopped".into(), text: "I stopped, because the model repeated the same step.".into(), why: why::REPEATED }, why::REPEATED);
            }
            if call.action == "vault.get" {
                r.heard.extend(arg(&call.args, "key").map(str::to_string));
            }
            self.emit(Event::Step(id, n, "call", describe(&call.action, &self.actions.with_paths(&call.args))));
            let in_web = ["web.", "tabs.", "page."].iter().any(|a| call.action.starts_with(a));
            let tokens = turn.timings.cache_n + turn.timings.prompt_n + turn.timings.predicted_n;
            let not_run = |policy, out| Done { policy, ..plain(out) };
            let done = if r.denied && change {
                not_run("not run: the user said no before", err("denied", Some("auto")))
            } else if call.action == "undo.apply" && !was_shown(&r.conv, arg(&call.args, "undo_id").unwrap_or("")) {
                // A guessed number is often a real one, of another change.
                not_run("not run: a guessed undo number", err("not_found", Some("You did not look yet which changes there are. Call undo.find, then use the handle of the right one.")))
            } else if in_web && self.hub.vault.blind() {
                let why = self.hub.vault.trouble().map_or("A secret value cannot be read from the keyring.", |t| t.text());
                if !std::mem::replace(&mut r.blind_said, true) {
                    self.emit(Event::Step(id, n, "note", format!("{why} Until then I read no web pages, because I could not keep your secret values out of what a model gets.")));
                }
                not_run("not run: no keyring", err("unavailable", Some(&format!("{why} Web pages cannot be used until then. Tell the user, and do not try again."))))
            } else if !in_web && call.action != "vault.get" && call.args.iter().any(|(_, v)| v.contains(WORD) && self.hub.vault.put(v).is_ok_and(|p| !matches!(p, vault::Put::Text(_)))) {
                not_run("not run: a key in place of a value", err("invalid_arg", Some("vault:<key> works only in page.fill and page.type. Read a normal value with vault.get, and write the value itself here.")))
            } else if r.past && ["page.fill", "page.type", "page.click"].contains(&call.action.as_str()) {
                not_run("not run: after the known part of the form", err("failed", Some(PAST)))
            } else if ["page.fill", "page.type", "page.click"].contains(&call.action.as_str()) && r.fresh > 0 && handles(&call.args).iter().any(|h| !shown_since(&r.conv[r.fresh..], h)) {
                not_run(AGED, err("not_found", Some("The page was changed since you read it. First call tabs.get with what=elements, then use the handles that it shows.")))
            } else if other_tab {
                not_run("not run: a tab that Claude did not open", err("not_found", Some("You may only use tabs that you opened with web.open for this request, and elements that tabs.get showed you there.")))
            } else if same == 1 {
                not_run("not run: repeated call", err("failed", Some("You already made this call. Use its result above and answer the user.")))
            } else if change || (r.job.claude && claude::private(&call.action)) || (!r.no_folder.load(Ordering::Relaxed) && self.actions.wanted(&call.args).is_some()) {
                // Reading in a folder that is not allowed yet asks too (D90), and so does what Claude reads (D91).
                let start = Instant::now();
                r.left = until.saturating_duration_since(start);
                let why = found.map(|_| FOUND).or(named.then_some("allow: the address is in the request"));
                if let Some(i) = found {
                    r.found[i].1 -= 1;
                }
                if free && let Ok(a) = web_address(&call.args) {
                    r.sites.extend([a.host, a.text]);
                }
                match self.change(r, call, call_id, tokens, why, in_empty)? {
                    Some(back) => r = back,
                    None => return Ok(Flow::Aside),
                }
                // The time limit is for the work of the model, not for the change.
                until += start.elapsed();
                continue;
            } else if call.action == "undo.find" {
                plain(self.undo_find(&call.args, &r.program)?)
            } else {
                // As it is before the reading: a change during it counts as later.
                let file = if call.action == "files.read" { self.actions.guard.check(&self.actions.resolve(arg(&call.args, "file").unwrap_or(""))).ok().map(|p| (version(&p), p)) } else { None };
                self.actions.cancel = cancel.clone();
                self.actions.trail = r.trail.clone();
                let mut d = self.actions.look(&r.words, &call.action, &call.args, !r.no_folder.load(Ordering::Relaxed));
                if let Some(i) = found {
                    r.found[i].1 -= 1;
                    if !d.policy.starts_with("blocked") {
                        d.policy = FOUND;
                    }
                }
                if let Some((v, p)) = file.filter(|_| d.shown.ok) {
                    guard(&r.reads).insert(p, v);
                }
                d
            };
            self.settle(&mut r, Change { call, id: call_id, tokens, news: channel().1 }, done)?;
        }
    }

    fn late(&self, r: &Running) -> End {
        let seconds = if r.job.claude { self.cfg.claude_seconds } else { self.cfg.max_seconds };
        End { kind: "stopped".into(), text: format!("I stopped, because this took longer than {seconds} seconds."), why: why::TIME }
    }

    /// The changes of this program that can be undone, the newest first.
    fn undo_find(&self, args: &[(String, String)], program: &str) -> Result<Outcome, String> {
        let days = match arg(args, "since") {
            Some("today") => 1,
            Some("week") => 7,
            _ => 0,
        };
        let now = clock::now();
        let midnight = |t: i64| self.clock.minute(t).split(' ').next().unwrap_or("").to_string();
        let mut rows: Vec<_> = self.rec().changes(200, Some(program))?;
        rows.retain(|c| c.can_undo && (days == 0 || if days == 1 { midnight(c.t) == midnight(now) } else { now - c.t < days * 86_400 }));
        if rows.is_empty() {
            return Ok(err("not_found", Some("There is no change that can be undone. Tell the user.")));
        }
        let more = rows.len().saturating_sub(10);
        let text = |k: &str, v: String| (k.to_string(), Scalar::Text(v));
        let data = rows.iter().take(10).map(|c| Ordered(vec![text("h", format!("u{}", c.id)), text("action", c.action.clone()), text("target", c.target.clone()), text("when", self.clock.minute(c.t)), text("author", "me".into())])).collect();
        let mut out = plain(err("", None)).shown;
        (out.ok, out.error, out.data, out.more) = (true, None, Some(Data::Rows(data)), (more > 0).then_some(more as u32));
        Ok(out)
    }

    /// One model turn. The exact body is recorded before it is sent.
    fn turn(&mut self, id: i64, n: u32, conv: &[Msg], cancel: &AtomicBool, pause: &AtomicBool, until: Instant) -> Result<(i64, Turn), Stop> {
        let clean: Vec<Msg> = conv.iter().map(|m| Msg { role: m.role, text: self.hub.vault.hide(&m.text) }).collect();
        let mut messages = native_messages(&clean, &[]).0;
        messages[0] = format!("{{\"role\":\"system\",\"content\":{}}}", json_str(SYSTEM_TEXT_NATIVE));
        let body = format!(
            "{{\"messages\":[{}],\"tools\":[{}],\"parallel_tool_calls\":false,\"temperature\":0,\"seed\":{SEED},\"max_tokens\":{MAX_TOKENS},\"cache_prompt\":true,\"stream\":true}}",
            messages.join(","),
            self.tools.join(",")
        );
        let turn_id = self.rec().turn(id, n, &body)?;
        let (mut turn, mut sent) = (Turn::default(), None::<Instant>);
        let r = watched(cancel, pause, Some(until), |halt| stream::chat(self.llama.addr, &body, halt, &mut turn, |t| {
            if !t.reasoning.is_empty() && sent.is_none_or(|s| s.elapsed() > THINKING_EVERY) {
                sent = Some(Instant::now());
                self.emit(Event::Step(id, n, "thinking", t.reasoning.clone()));
            }
        }));
        let (stopped, late) = (cancel.load(Ordering::Relaxed), Instant::now() > until);
        if !turn.reasoning.is_empty() {
            self.emit(Event::Step(id, n, "thinking", turn.reasoning.clone()));
        }
        let error = match &r {
            Ok(()) => None,
            Err(StreamError::Cancelled) => Some(if !stopped && late { "time limit" } else { "cancelled" }.to_string()),
            Err(StreamError::Failed(e)) => Some(e.clone()),
        };
        self.rec().turn_end(turn_id, &turn, &turn.call_text(), error.as_deref())?;
        match r {
            Ok(()) => Ok((turn_id, turn)),
            Err(StreamError::Cancelled) if stopped => Err(Stop::Cancelled),
            Err(StreamError::Cancelled) if late => Err(Stop::Late),
            Err(StreamError::Cancelled) => {
                self.rec().dropped(turn_id)?;
                Err(Stop::Paused)
            }
            Err(StreamError::Failed(e)) => {
                self.llama.clean_up();
                Err(Stop::Error(format!("The model server failed: {e}")))
            }
        }
    }

    fn answer(&self, conv: &mut Vec<Msg>, out: &Outcome) -> Result<String, String> {
        let text = render::result_text(out, &self.vocab, Format::B)?;
        conv.push(Msg { role: Role::Os, text: text.clone() });
        Ok(text)
    }

    fn remember(&mut self, program: &str, call: &parse::Call, out: &Outcome) {
        let result = if out.ok { "ok".to_string() } else { format!("error={}", out.error.as_deref().unwrap_or("")) };
        let args = Ordered(call.args.iter().map(|(k, v)| (k.clone(), Scalar::Text(v.chars().take(80).collect()))).collect());
        let line = AgentAction { t: self.clock.hm(clock::now()), who: "agent".into(), action: call.action.clone(), args, result };
        let change = out.undo.as_ref().and_then(|u| u.strip_prefix('u')?.parse().ok());
        self.last_actions.insert(0, Past { program: program.into(), change, line });
        if let Some((i, _)) = self.last_actions.iter().enumerate().filter(|(_, p)| p.program == program).nth(KEEP_LAST) {
            self.last_actions.remove(i);
        }
    }
}

/// The last actions as the model sees them. It takes this list for the truth: from an old `ok` it
/// says "done" without looking. So only the program's own actions that still hold are shown, and
/// without undo numbers: of several it often takes an old one, but from `undo.find` the right one.
fn still_true(past: &[Past], program: &str, holds: impl Fn(i64) -> bool) -> Vec<LastAction> {
    let shown = |p: &&Past| {
        p.program == program
            && !p.line.action.starts_with("undo.")
            && match p.change {
                Some(id) => holds(id),
                // A change that was made, but without a way to look at it again, is left out too.
                None => p.line.result != "ok" || !is_change(&p.line.action),
            }
    };
    past.iter().filter(shown).take(SHOWN_LAST).map(|p| LastAction::Agent(p.line.clone())).collect()
}

fn opening(state: &str, way: &str, request: &str) -> Vec<Msg> {
    let way = if way.is_empty() { String::new() } else { format!("{way}\n\n") };
    vec![Msg { role: Role::System, text: String::new() }, Msg { role: Role::User, text: format!("{state}\n\n{way}REQUEST\n{request}") }]
}

/// The number of the step that this call is: the next one with its action, else the first.
fn step_of(way: &[String], at: usize, action: &str) -> Option<usize> {
    let is = |a: &String| a == action;
    way.iter().skip(at).position(is).map(|i| at + i + 1).or_else(|| way.iter().position(is).map(|i| i + 1))
}

/// The search that found exactly this address, if one more of its pages may be opened.
fn found(searches: &[(Vec<String>, usize)], url: &str) -> Option<usize> {
    searches.iter().position(|(l, left)| *left > 0 && l.iter().any(|u| u == url))
}

/// The question of an `ask` and its choices. What is more than the buttons stands in the question.
fn question(args: &[(String, String)]) -> (String, Vec<String>) {
    let mut text = arg(args, "question").unwrap_or("").trim().to_string();
    let mut options: Vec<String> = arg(args, "options").unwrap_or("").split('|').map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
    if options.len() > MAX_CHOICES && !text.is_empty() {
        text += &format!("\nAlso possible: {}", options[MAX_CHOICES..].join(", "));
    }
    options.truncate(MAX_CHOICES);
    (text, options)
}

/// The result of a change, if it is there. The first news may be that it waits.
fn ended(news: &Receiver<News>) -> Option<Result<Done, Stop>> {
    news.try_iter().find_map(|n| if let News::Done(d) = n { Some(d) } else { None })
}

/// Runs `f` with a sign that is set when the request is stopped or paused, or when its time is over.
fn watched<T>(cancel: &AtomicBool, pause: &AtomicBool, until: Option<Instant>, f: impl FnOnce(&AtomicBool) -> T) -> T {
    /// Also when `f` panics, else the scope waits for ever.
    struct Over<'a>(&'a AtomicBool);
    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let (halt, over) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|s| {
        let _over = Over(&over);
        s.spawn(|| {
            while !over.load(Ordering::Relaxed) && !halt.load(Ordering::Relaxed) {
                if cancel.load(Ordering::Relaxed) || pause.load(Ordering::Relaxed) || until.is_some_and(|u| Instant::now() > u) {
                    halt.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        f(&halt)
    })
}

/// Somebody else worked on the page or the files: what the model read is old.
fn look_again(r: &Running, done: &str) -> String {
    let how = match r.tabs.last() {
        Some(t) => format!("What you read of the page before is old, and so are its handles. First call tabs.get with tab={t} and what=elements. A field without `empty` is filled: leave it as it is, fill only what is empty or wrong, and go on with REQUEST from there."),
        None => "What you read before may be old. Look again before you change anything, do nothing that is done already, and go on with REQUEST.".into(),
    };
    format!("{done} {how}{}", sent_note(r))
}

fn sent_note(r: &Running) -> &'static str {
    if r.tabs.is_empty() || r.pressed_before.is_empty() { "" } else { " Careful: a button was pressed before that may have sent the form. If the page says that the form was sent or received, do not send it again: reply. If you cannot tell, call ask." }
}

/// Which fields of the page are not right after this call, as far as its results say it.
fn note_wrong(l: &mut HashMap<String, &'static str>, call: &parse::Call, out: &Outcome) {
    if !out.ok {
        return;
    }
    match call.action.as_str() {
        // Another page, or the same one with nothing said about it.
        "web.open" | "page.click" => l.clear(),
        "page.fill" | "page.type" => handles(&call.args).iter().for_each(|h| {
            l.remove(h);
        }),
        "tabs.get" => {}
        _ => return,
    }
    if let Some(Data::Rows(rows)) = &out.data {
        for r in rows {
            let of = |k: &str| r.0.iter().find(|x| x.0 == k).map(|x| x.1.to_string()).unwrap_or_default();
            let (h, flags) = (of("handle"), of("flags"));
            let has = |w: &str| flags.split(", ").any(|f| f == w);
            match () {
                _ if has("error") || flags.split(", ").any(|f| f.starts_with("error: ")) || has("not taken by the page") => l.insert(h, why::PAGE),
                _ if has("required") && (has("empty") || has("not checked")) => l.insert(h, why::EMPTY),
                _ => l.remove(&h),
            };
        }
    }
}

/// The elements of a page that a call names.
fn handles(args: &[(String, String)]) -> Vec<String> {
    let is = |h: &str| h.strip_prefix('e').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    let fields = arg(args, "fields").unwrap_or("").split(['\n', '|']).filter_map(|l| l.split_once('=')).map(|(h, _)| h.trim().to_string()).filter(|h| is(h));
    arg(args, "element").map(|h| h.trim().to_string()).into_iter().chain(fields).collect()
}

/// Has a result since then named this handle?
fn shown_since(conv: &[Msg], handle: &str) -> bool {
    conv.iter().filter(|m| m.role == Role::Os).any(|m| m.text.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == handle))
}

/// The specs are part of the program, so it runs without the repo.
pub fn vocab() -> Result<Vocab, String> {
    let mut v = Vocab::from_texts(include_str!("../../../training/vocab/01-action-vocabulary.md"), include_str!("../../../training/vocab/07-about-texts.md"))?;
    // In the app only: without this the model writes the title of a new section as plain text.
    if let Some(a) = v.actions.get_mut("docs.write") {
        a.about = a.about.replace(" Changes state;", " The text is Markdown: a title starts with #. Changes state;");
    }
    // In the app only: a long page or mail is read in parts, as a file is with files.read.
    for name in ["tabs.get", "email.get"] {
        if let Some(a) = v.actions.get_mut(name) {
            a.args.extend(["match", "start"].map(|n| Arg { name: n.into(), optional: true, closed: None }));
        }
    }
    if let Some(a) = v.actions.get_mut("email.find") {
        a.args.push(Arg { name: "unread".into(), optional: true, closed: Some(vec!["yes".into()]) });
    }
    // In the app only: the saved values of the user (D104).
    if let Some(a) = v.actions.get_mut("ask") {
        a.args.push(Arg { name: "key".into(), optional: true, closed: None });
        a.about = "Ask the user a question and wait for the answer. key is a short name for a lasting fact about the user, such as notice_period: the answer is saved under it. Leave key out for anything else. Read only.".into();
    }
    if let Some(a) = v.actions.get("tabs.get").cloned() {
        v.actions.insert("vault.get".into(), agentos_core::vocab::Action { args: vec![Arg { name: "key".into(), optional: false, closed: None }], about: "Read one saved value of the user by its key. Read only.".into(), order: v.actions.len(), ..a });
    }
    // In the app only: some sites refuse the browser of the assistant.
    if let Some(a) = v.actions.get_mut("web.open") {
        a.args.push(Arg { name: "where".into(), optional: true, closed: Some(vec!["own_browser".into()]) });
    }
    // Without this the model guesses the form of a time.
    if let Some(a) = v.actions.get_mut("calendar.create") {
        a.about = "Add a calendar event. Times are YYYY-MM-DD HH:MM, or YYYY-MM-DD for a whole day. Changes state; undo available.".into();
    }
    Ok(v)
}

/// One answer of Claude with its record: the number of the turn, and what came.
#[allow(clippy::too_many_arguments)]
fn said(hub: &Hub, c: &Claude, id: i64, n: u32, system: &str, prompt: &str, limit: Duration, cancel: &AtomicBool) -> Result<(i64, Result<Turn, Broken>), String> {
    // The one way of a text to Claude: no secret value of the vault goes with it (D104).
    let prompt = &hub.vault.hide(prompt);
    let turn_id = guard(&hub.record).turn(id, n, &format!("{{\"system\":{},\"prompt\":{}}}", json_str(system), json_str(prompt)))?;
    let r = c.ask(system, prompt, limit, cancel);
    let (none, why) = (Turn::default(), r.as_ref().err().map(|e| format!("{e:?}")));
    guard(&hub.record).turn_end(turn_id, r.as_ref().unwrap_or(&none), r.as_ref().map_or("", |t| &t.content), why.as_deref())?;
    Ok((turn_id, r))
}

/// What was written of a `reply`, `ask` or `suggest` that hit the length limit.
fn cut_reply(turn: &Turn) -> Option<String> {
    let text = match turn.calls.first() {
        Some((name, args)) if render::META.contains(&name.as_str()) => {
            // Close the open string. The cut may fall inside an escape, so drop up to 6 characters.
            (0..=6).find_map(|drop| {
                let end = args.char_indices().rev().nth(drop.max(1) - 1).map(|(i, _)| i)?;
                let head = if drop == 0 { args.as_str() } else { &args[..end] };
                let call = parse::parse(&format!("<call>{{\"action\":\"reply\",\"args\":{head}\"}}}}</call>"), Format::B)?;
                call.args.into_iter().find(|(k, _)| k != "options").map(|(_, v)| v)
            })?
        }
        Some(_) => return None,
        None => turn.content.clone(),
    };
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

/// Has a result named this handle to the model?
fn was_shown(conv: &[Msg], handle: &str) -> bool {
    let h = format!("\"{}\"", handle.trim());
    conv.iter().any(|m| m.role == Role::Os && m.text.contains(&h))
}

fn is_cleared(m: &Msg) -> bool {
    m.text.ends_with(CLEARED)
}

/// Takes long results out of the prompt, except the newest. The record keeps them.
fn clear_old(conv: &mut [Msg]) {
    let results: Vec<usize> = conv.iter().enumerate().filter(|(_, m)| m.role == Role::Os).map(|(i, _)| i).collect();
    for i in results.iter().rev().skip(KEEP_RESULTS) {
        if conv[*i].text.len() > LONG_RESULT && !is_cleared(&conv[*i]) {
            conv[*i].text = conv[*i].text.chars().take(KEPT_HEAD).chain(CLEARED.chars()).collect();
        }
    }
}

pub fn args_json(args: &[(String, String)]) -> String {
    format!("{{{}}}", args.iter().map(|(k, v)| format!("{}:{}", json_str(k), json_str(v))).collect::<Vec<_>>().join(","))
}

/// A call of an older record in plain words. A handle such as f2 says nothing any more.
pub fn old_step(action: &str, args: &str) -> String {
    let handle = |v: &str| v.len() < 6 && v.starts_with(|c: char| c.is_ascii_lowercase()) && v.len() > 1 && v[1..].bytes().all(|b| b.is_ascii_digit());
    let args = parse::parse(&format!("<call>{{\"action\":\"x\",\"args\":{args}}}</call>"), Format::B).map(|c| c.args).unwrap_or_default();
    describe(action, &args.into_iter().filter(|(_, v)| !handle(v)).collect::<Vec<_>>())
}

/// The call in plain words, from its real arguments.
fn describe(action: &str, args: &[(String, String)]) -> String {
    let what = match action {
        "files.find" => "Find files",
        "files.get" => "File details",
        "files.read" => "Read file",
        "system.get" => "System",
        "processes.find" => "Running programs",
        "tools.find" => "Look for a tool",
        "tabs.find" => "Look for an open web page",
        "tabs.get" => "Read a web page",
        "tabs.focus" => "Show a web page",
        "tabs.close" => "Close a web page",
        "page.click" => "Click in a web page",
        "page.type" => "Type into a web page",
        "page.fill" => "Fill in a web page",
        "web.find" => "Search the web",
        "web.open" => "Open a web page",
        "email.find" => "Look for mail",
        "email.get" => "Read a mail",
        "email.create" => "Write an email draft",
        "email.send" => "Send a mail",
        "calendar.find" => "Look into the calendar",
        "calendar.create" => "Add an event",
        "claude.find" => "Look into the sessions with Claude",
        "claude.get" => "Read a session with Claude",
        "calendar.delete" => "Delete an event",
        "files.create" => "Create",
        "docs.create" => "Create a document",
        "docs.export" => "Export a document",
        "docs.edit" => "Change text in a document",
        "docs.write" => "Add text to a document",
        "docs.set" => "Change the look of text in a document",
        "sheets.get" => "Read a spreadsheet",
        "sheets.set" => "Change a cell",
        "files.write" => "Write file",
        "files.edit" => "Change text in a file",
        "files.move" => "Move",
        "files.copy" => "Copy",
        "files.compress" => "Pack",
        "files.extract" => "Unpack",
        "files.delete" => "Move to the trash",
        "undo.find" => "Look for changes to undo",
        "vault.get" => "Read a value of My data",
        "undo.apply" => "Undo",
        a => a,
    };
    let args: Vec<String> = args.iter().map(|(k, v)| if v == "*" { "everything".into() } else if v.chars().count() > 200 { format!("{k} {}…", v.chars().take(200).collect::<String>()) } else { format!("{k} {v}") }).collect();
    if args.is_empty() { what.to_string() } else { format!("{what}: {}", args.join(", ")) }
}

fn summary(o: &Outcome) -> String {
    let more = o.more.map(|m| format!(", {m} more")).unwrap_or_default();
    match (&o.data, &o.text, o.error.as_deref()) {
        (_, _, Some("not_found")) => "Nothing found".into(),
        (_, _, Some("blocked")) => format!("Blocked: {}", o.hint.as_deref().unwrap_or("the assistant may not do this")),
        (_, _, Some("denied")) => "You said no. Nothing was changed.".into(),
        (_, _, Some(e)) => format!("Failed: {}", o.hint.as_deref().unwrap_or(e)),
        (Some(Data::Rows(r)), _, _) => {
            // Paths and names; for system facts, which have neither, all values.
            let line = |r: &Ordered<Scalar>| match r.get("path").or(r.get("name")).or(r.get("title")).or(r.get("label")).or(r.get("subject")) {
                Some(x) => x.to_string(),
                None => r.0.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "),
            };
            let mut s = r.iter().take(SHOWN_ROWS).map(line).collect::<Vec<_>>().join("\n");
            let rest = r.len().saturating_sub(SHOWN_ROWS) as i64 + o.more.map_or(0, |m| m as i64);
            if rest > 0 {
                s += &format!("\nand {rest} more");
            }
            if let Some(t) = &o.text {
                s += &format!("\n{} lines read", t.lines().count());
            }
            s
        }
        (_, Some(t), _) => format!("{} lines read{more}", t.lines().count()),
        _ => o.changed.as_ref().map_or("Done".into(), |c| format!("Done: {c}")),
    }
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod release_tests;
#[cfg(test)]
#[path = "form_tests.rs"]
mod form_tests;
#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;
#[cfg(test)]
#[path = "own_tests.rs"]
mod own_tests;
#[cfg(test)]
#[path = "stuck_tests.rs"]
mod stuck_tests;
#[cfg(test)]
#[path = "follow_tests.rs"]
mod follow_tests;
#[cfg(test)]
#[path = "vault_tests.rs"]
mod vault_tests;
#[cfg(test)]
#[path = "ask_tests.rs"]
pub mod ask_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_long_results_are_cleared() {
        let os = |n: usize| Msg { role: Role::Os, text: "x".repeat(n) };
        let mut c = vec![os(5000), os(10), os(5000), os(5000), os(5000)];
        clear_old(&mut c);
        assert_eq!(c.iter().map(|m| m.text.len()).collect::<Vec<_>>(), [KEPT_HEAD + CLEARED.len(), 10, 5000, 5000, 5000]);
        assert!(is_cleared(&c[0]) && !is_cleared(&c[2]));
    }

    #[test]
    fn a_guessed_undo_number_is_not_shown() {
        let conv = [Msg { role: Role::User, text: "undo \"u1\"".into() }, Msg { role: Role::Os, text: "{\"data\":[{\"handle\":\"u12\"}]}".into() }];
        assert_eq!(["u1", "u12", " u12 ", "u2", ""].map(|h| was_shown(&conv, h)), [false, true, true, false, false]);
    }

    #[test]
    fn a_cut_reply_keeps_what_was_written() {
        for end in ["", "\\", "\\u00"] {
            let args = format!("{{\"text\":\"line 1\\nline 2{end}");
            let t = Turn { calls: vec![("reply".into(), args)], ..Turn::default() };
            assert_eq!(cut_reply(&t).as_deref(), Some("line 1\nline 2"), "{end}");
        }
        let t = Turn { calls: vec![("files.find".into(), "{\"query\":\"a".into())], ..Turn::default() };
        assert_eq!(cut_reply(&t), None);
    }

    #[test]
    fn last_actions_show_only_what_still_holds() {
        let past = |program: &str, action: &str, change: Option<i64>, result: &str| Past { program: program.into(), change, line: AgentAction { t: "10:00".into(), who: "agent".into(), action: action.into(), args: Ordered(vec![]), result: result.into() } };
        let list = [
            past("other", "files.create", Some(9), "ok"),
            past("me", "undo.apply", None, "ok"),
            past("me", "files.delete", Some(8), "ok"),
            past("me", "files.edit", Some(7), "ok"),
            past("me", "files.write", None, "ok"),
            past("me", "files.read", None, "ok"),
            past("me", "files.move", None, "error=denied"),
            past("me", "files.copy", Some(6), "ok"),
        ];
        let show = |f: &dyn Fn(i64) -> bool| still_true(&list, "me", f).iter().map(|a| if let LastAction::Agent(a) = a { format!("{} {}", a.action, a.result) } else { String::new() }).collect::<Vec<_>>();
        assert_eq!(show(&|_| true), ["files.delete ok", "files.edit ok", "files.read ok", "files.move error=denied", "files.copy ok"]);
        assert_eq!(show(&|i| i == 7), ["files.edit ok", "files.read ok", "files.move error=denied"]);
    }

    #[test]
    fn a_question_has_up_to_four_buttons() {
        let q = |t: &str, o: &str| question(&[("question".into(), t.into()), ("options".into(), o.into())]);
        assert_eq!(q(" Which day? ", "Fri| Sat ||"), ("Which day?".into(), vec!["Fri".into(), "Sat".into()]));
        let (t, o) = q("Which?", "a|b|c|d|e|f");
        assert_eq!((t.as_str(), o.len()), ("Which?\nAlso possible: e, f", 4), "none is lost");
        assert_eq!(question(&[]), (String::new(), vec![]));
    }

    #[test]
    fn offered_tools_exist() {
        let v = vocab().unwrap();
        let all = Has { office: true, browser: true, mail: true, calendar: true, logs: true };
        assert!(offered(all).iter().all(|n| v.actions.contains_key(*n)));
        assert!(offered(all).is_sorted() && offered(all).len() == 45);
        // Without the new parts the list is as before.
        assert_eq!(offered(Has { office: true, ..Has::default() }).iter().filter(|n| ["web", "tabs", "page", "vault", "email", "calendar", "claude"].contains(&n.split('.').next().unwrap())).count(), 0);
        // The folder for a change is asked for, so changes are always there (D90).
        assert!(["undo.apply", "files.move"].iter().all(|n| offered(Has::default()).contains(n)));
        // What the list calls a change is what 01 calls one.
        for n in offered(all).into_iter().filter(|n| !["tabs.focus", "web.find"].contains(n)) {
            let k = v.actions[n].kind.as_str();
            assert_eq!(is_change(n), k.starts_with("change") || k == "risky", "{n}: {k}");
        }
    }
}
