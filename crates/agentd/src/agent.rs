//! One request from start to end: state summary, model turns, read actions, answer. Everything goes
//! into the record as it happens (D63).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use agentos_core::chat::{Msg, Role};
use agentos_core::parse;
use agentos_core::render::{self, Format, SYSTEM_TEXT_NATIVE, json_str};
use agentos_core::server::native_messages;
use agentos_core::stream::{self, StreamError, Turn};
use agentos_core::types::{AgentAction, Data, LastAction, OrNone, Ordered, Outcome, RecentFile, Scalar, State, User};
use agentos_core::vocab::Vocab;

use crate::actions::{Actions, Done, arg, err, is_change, offered, plain};
use crate::approval::{self, Question, Said};
use crate::changes::{Op, Plan, Undo, failed};
use crate::clock::{self, Clock};
use crate::config::Config;
use crate::llama::{self, Llama, LoadError};
use crate::queue::Job;
use crate::record::Record;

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
/// Open questions that are kept, of all programs together.
const MAX_OPEN: usize = 8;
const THINKING_EVERY: Duration = Duration::from_millis(150);
/// Added to the system text when the settings allow no changes (D67). Without it the model may ask "should
/// I do it?" first, or offer to do it.
const READ_ONLY: &str = "You cannot change anything yet: you cannot delete, move, trash, rename, create or edit files, or change settings or programs. When the user asks for a change, your next call is reply: say that you cannot do it. Do not ask which one or whether to do it, and do not offer to make the change in another way.";

/// What the window is told.
#[derive(Debug, Clone)]
pub enum Event {
    /// `off`, `waiting` (another program has the model, or memory is short), `loading`, `ready`, `busy`, `failed` and a text.
    State(&'static str, String),
    /// Request, step number, kind (`thinking`, `call`, `result`), text.
    Step(i64, u32, &'static str, String),
    /// Request, kind (`reply`, `ask`, `suggest`, `cancelled`, `error`, `stopped`), text.
    Finished(i64, String, String),
    /// Request and how many are before it; 0 = it runs now.
    Queued(i64, u32),
    /// Request, where its question to the user stands (`open`, `closed` = no window shows it,
    /// `answered`), and what is asked.
    Approval(i64, &'static str, String),
}

/// What other threads ask of an open question.
#[derive(Default)]
pub struct ShowAgain(pub Mutex<Option<String>>);

/// Who asked for a change.
struct Asker<'a> {
    request: i64,
    call: Option<i64>,
    text: &'a str,
    program: &'a str,
}

pub type Emit = Box<dyn Fn(Event) + Send>;

/// A conversation that waits for the user's answer to `ask`.
struct Open {
    conv: Vec<Msg>,
    request: i64,
}

pub struct Agent {
    cfg: Config,
    vocab: Vocab,
    offered: Vec<&'static str>,
    tools: Vec<String>,
    actions: Actions,
    /// The question window, and where old versions of files are kept.
    question_program: PathBuf,
    backups: PathBuf,
    /// The last look for old versions to delete.
    cleaned: Option<Instant>,
    show_again: Arc<ShowAgain>,
    clock: Clock,
    record: Arc<Mutex<Record>>,
    llama: Llama,
    emit: Emit,
    /// The oldest first.
    open: Vec<Open>,
    last_actions: Vec<LastAction>,
    last_used: Instant,
    loaded: Instant,
    looked: Instant,
    state: &'static str,
    /// The state and text last sent out.
    said: (&'static str, String),
}

struct End {
    kind: String,
    text: String,
}

enum Stop {
    Cancelled,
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
    pub fn new(cfg: Config, actions: Actions, record: Arc<Mutex<Record>>, question_program: PathBuf, backups: PathBuf, show_again: Arc<ShowAgain>, emit: Emit) -> Result<Agent, String> {
        let vocab = vocab()?;
        let offered = offered(!actions.guard.change_roots.is_empty(), actions.office.is_some());
        let tools = offered.iter().map(|n| render::tool_schema(n, &vocab).ok_or(format!("`{n}` is not in the vocabulary"))).collect::<Result<_, _>>()?;
        let llama = Llama::new(cfg.port);
        Ok(Agent { cfg, vocab, offered, tools, actions, question_program, backups, cleaned: None, show_again, clock: Clock::new()?, record, llama, emit, open: Vec::new(), last_actions: Vec::new(), last_used: Instant::now(), loaded: Instant::now(), looked: Instant::now(), state: "off", said: ("off", String::new()) })
    }

    fn rec(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(|p| p.into_inner())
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
                (self.emit)(Event::State(s, text.to_string()));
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

    /// Called often while nothing runs: notices a finished load, a dead server, and idle time.
    pub fn tick(&mut self) {
        if self.cleaned.is_none_or(|c| c.elapsed() > DAY) {
            self.cleaned = Some(Instant::now());
            let r = self.rec().clean(&self.backups, clock::now_ms() - KEEP_DAYS * 86_400_000);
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

    /// `free` is called just before the window hears of the end: a question is open; the model could
    /// not be loaded.
    pub fn handle(&mut self, job: &Job, program: &str, cancel: &AtomicBool, free: impl FnOnce(bool, bool)) {
        let id = job.id;
        let r = match job.undo {
            Some(change) => self.undo(job, program, change, cancel),
            None => self.request(job, program, cancel),
        };
        let (kind, answer, error) = match r {
            Ok(e) => (e.kind, e.text, None),
            Err(Stop::Late) => ("stopped".to_string(), format!("I stopped, because this took longer than {} seconds.", self.cfg.max_seconds), None),
            Err(Stop::Cancelled) => ("cancelled".to_string(), String::new(), None),
            Err(Stop::Error(e)) => ("error".to_string(), String::new(), Some(e)),
        };
        let saved = self.rec().end(id, &kind, &answer, error.as_deref());
        let shown = match (error, saved) {
            (Some(e), _) => e,
            (None, Err(e)) => format!("{answer}\n\n(This request was not recorded: {e})"),
            (None, Ok(())) => answer,
        };
        self.last_used = Instant::now();
        if self.llama.running() && self.state == "busy" {
            self.set_state("ready", "");
        }
        free(kind == "ask", job.undo.is_none() && self.state == "failed");
        (self.emit)(Event::Finished(id, kind, shown));
    }

    fn state_summary(&mut self) -> State {
        let now = clock::now();
        let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
        let recent_files = self.actions.recent(5).into_iter().map(|(h, path, modified)| RecentFile { h, path, modified, open_in: None }).collect();
        State {
            time: self.clock.state_time(now),
            user: User { name: user, home: self.actions.guard.home.display().to_string() },
            // GNOME on Wayland does not tell other programs about windows and selections.
            active: OrNone::None,
            windows: vec![],
            recent_files,
            selection: OrNone::None,
            pending: vec![],
            last_actions: self.last_actions.clone(),
        }
    }

    fn request(&mut self, job: &Job, program: &str, cancel: &AtomicBool) -> Result<End, Stop> {
        let (id, text) = (job.id, &job.text);
        self.rec().run(id)?;
        let state = render::state_block(&self.state_summary());
        self.rec().input(id, &state, &format!("[{}]", self.tools.join(",")))?;
        self.load(cancel).map_err(|e| match e {
            LoadError::Failed(e) => Stop::Error(e),
            _ => Stop::Cancelled,
        })?;
        self.set_state("busy", "");
        let mut until = Instant::now() + Duration::from_secs(self.cfg.max_seconds);
        let mut conv = match job.continues {
            Some(q) => {
                let Some(i) = self.open.iter().position(|o| o.request == q) else {
                    return Err(Stop::Error("That question is no longer open. Please ask again.".into()));
                };
                let mut c = self.open.remove(i).conv;
                c.push(Msg { role: Role::User, text: format!("{text}\n{state}") });
                c
            }
            None => vec![Msg { role: Role::System, text: String::new() }, Msg { role: Role::User, text: format!("{state}\n\nREQUEST\n{text}") }],
        };
        // Each call with the place of its result in `conv`; true = a change that the user was asked about.
        let mut made: Vec<(String, Vec<(String, String)>, usize, bool)> = Vec::new();
        // The user said no to a change: no other way is tried (D35).
        let mut denied = false;
        let mut bad = 0;
        for n in 1..=self.cfg.max_steps {
            // The model may have been unloaded while a question was open.
            if !self.llama.running() {
                let start = Instant::now();
                self.load(cancel).map_err(|e| match e {
                    LoadError::Failed(e) => Stop::Error(e),
                    _ => Stop::Cancelled,
                })?;
                self.set_state("busy", "");
                until += start.elapsed();
            }
            let (turn_id, turn) = self.turn(id, n, &conv, cancel, until)?;
            // The same question again would only be cut again, so end here.
            if turn.finish == "length" {
                return match cut_reply(&turn) {
                    Some(t) => Ok(End { kind: "reply".into(), text: format!("{t}…\n\n{CUT}") }),
                    None => Err(Stop::Error("The model's step grew too long.".into())),
                };
            }
            let call_text = turn.call_text();
            conv.push(Msg { role: Role::Model, text: call_text.clone() });
            let Some(mut call) = parse::parse(&call_text, Format::B) else {
                bad += 1;
                if bad == MAX_BAD_IN_ROW {
                    return Err(Stop::Error("The model gave no readable answer.".into()));
                }
                let r = err("bad_call", Some("auto"));
                self.answer(&mut conv, &r)?;
                continue;
            };
            bad = 0;
            let written = args_json(&call.args);
            // The model often leaves `query` out when it wants everything.
            if call.action == "files.find" && !call.args.iter().any(|(k, _)| k == "query") {
                call.args.push(("query".into(), "*".into()));
            }
            let call_id = self.rec().call(turn_id, &call.action, &written, &args_json(&call.args))?;
            let offered: Vec<String> = self.offered.iter().map(|s| s.to_string()).collect();
            if let Err(r) = parse::check(&call, &self.vocab, &offered) {
                let hint = if r.error == "unknown_tool" { Some(format!("{} is not in your tool list. Use a listed tool, or tell the user it is not possible yet.", call.action)) } else { r.hint };
                let out = err(r.error, hint.as_deref());
                let shown = self.answer(&mut conv, &out)?;
                self.rec().call_end(call_id, "not a valid call", &shown, "")?;
                (self.emit)(Event::Step(id, n, "result", format!("Not possible: {}", call.action)));
                continue;
            }
            if render::META.contains(&call.action.as_str()) {
                let mut say = call.args.iter().find(|(k, _)| k != "options").map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                if let Some((_, o)) = call.args.iter().find(|(k, _)| k == "options") {
                    say += &o.split('|').map(|x| format!("\n• {}", x.trim())).collect::<String>();
                }
                self.rec().call_end(call_id, "allow", "", "")?;
                if call.action == "ask" {
                    self.open.push(Open { conv, request: id });
                    if self.open.len() > MAX_OPEN {
                        self.open.remove(0);
                    }
                }
                return Ok(End { kind: call.action, text: say });
            }
            // A reading call whose result was taken out may be made again. A change never.
            let change = is_change(&call.action);
            let same = made.iter().filter(|(a, b, at, _)| *a == call.action && *b == call.args && (change || !is_cleared(&conv[*at]))).count();
            if same == 2 {
                self.rec().call_end(call_id, "stopped: repeated call", "", "")?;
                return Ok(End { kind: "stopped".into(), text: "I stopped, because the model repeated the same step.".into() });
            }
            (self.emit)(Event::Step(id, n, "call", describe(&call.action, &self.actions.with_paths(&call.args))));
            let (out, full, policy) = if denied && change {
                (err("denied", Some("auto")), String::new(), "not run: the user said no before")
            } else if same == 1 {
                (err("failed", Some("You already made this call. Use its result above and answer the user.")), String::new(), "not run: repeated call")
            } else if change {
                let start = Instant::now();
                let d = self.change(&call.action, &call.args, Asker { request: id, call: Some(call_id), text, program }, cancel);
                if let Some(o) = &self.actions.office {
                    o.forget();
                }
                let d = d?;
                // The time limit is for the work, not for the user's decision.
                until += start.elapsed();
                denied |= d.shown.error.as_deref() == Some("denied");
                (d.shown, d.full, d.policy)
            } else if call.action == "undo.find" {
                (self.undo_find(&call.args)?, String::new(), "allow")
            } else {
                let d = self.actions.run(&call.action, &call.args);
                (d.shown, d.full, d.policy)
            };
            // After a change, what was read before may be different, and a change that could not even be
            // asked for may be possible now. One that the user was asked about never comes back.
            if change && out.ok {
                made.retain(|m| m.3);
            }
            made.push((call.action.clone(), call.args.clone(), conv.len(), change && policy.starts_with("ask")));
            let shown = self.answer(&mut conv, &out)?;
            self.rec().call_end(call_id, policy, &shown, if full.is_empty() { &shown } else { &full })?;
            (self.emit)(Event::Step(id, n, "result", summary(&out)));
            self.remember(&call, &out);
            let used = turn.timings.cache_n + turn.timings.prompt_n + turn.timings.predicted_n + (shown.len() / 3) as i64;
            if used > self.cfg.clear_above_tokens {
                clear_old(&mut conv);
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if Instant::now() > until {
                return Err(Stop::Late);
            }
        }
        Ok(End { kind: "stopped".into(), text: format!("I stopped after {} steps without an answer.", self.cfg.max_steps) })
    }

    // ---------- changes (D70) ----------

    /// Plan, ask, look again, do, write down.
    fn change(&mut self, action: &str, args: &[(String, String)], who: Asker, cancel: &AtomicBool) -> Result<Done, Stop> {
        let plan = match self.plan(action, args) {
            Ok(p) => p,
            Err(d) => return Ok(d),
        };
        let question = approval::text(&plan, who.text, who.program);
        let row = self.rec().change(who.request, who.call, action, &args_json(args), &plan.target, &question)?;
        let what = format!("{}: {}", plan.title, plan.target);
        let said = self.ask_user(who.request, &what, question, cancel);
        match said {
            Err(e) => {
                self.rec().change_end(row, "failed", &e, None)?;
                return Ok(Done { policy: "ask: no question window", ..failed("the user could not be asked") });
            }
            Ok(None) => {
                self.rec().change_end(row, "stopped", "Stopped before an answer. Nothing was changed.", None)?;
                return Err(Stop::Cancelled);
            }
            Ok(Some(false)) => {
                self.rec().change_end(row, "denied", "You said no. Nothing was changed.", None)?;
                return Ok(Done { policy: "ask: no", ..plain(err("denied", Some("auto"))) });
            }
            Ok(Some(true)) => {}
        }
        self.rec().change_runs(row)?;
        // The yes was for what the question showed. Is it still the same?
        let r = match self.plan(action, args) {
            Ok(now) if now == plan => self.actions.apply(&plan, &self.backups.join(row.to_string())),
            _ => Err("the files changed while the question was open".into()),
        };
        match r {
            Err(e) => {
                self.rec().change_end(row, "failed", &e, None)?;
                Ok(Done { policy: "ask: yes, but it failed", ..failed(&e) })
            }
            Ok(undo) => {
                let saved = match &plan.op {
                    Op::Undo { change, .. } => self.rec().undone(*change, row, &plan.changed),
                    _ => self.rec().change_end(row, "done", &plan.changed, undo.as_ref().map(Undo::to_text).as_deref()),
                };
                let mut out = plain(err("", None));
                out.shown.ok = true;
                out.shown.error = None;
                out.shown.changed = Some(plan.changed);
                out.shown.hint = plan.note;
                out.policy = "ask: yes";
                match saved {
                    Ok(()) => out.shown.undo = undo.map(|_| format!("u{row}")),
                    Err(e) => out.shown.hint = Some(format!("It was done, but it could not be written into the history, so it cannot be undone here ({e}). Tell the user.")),
                }
                Ok(out)
            }
        }
    }

    fn plan(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        if action != "undo.apply" {
            return self.actions.plan(action, args);
        }
        let none = || plain(err("not_found", Some("There is no such change that can be undone. Use undo.find, or tell the user.")));
        let id: i64 = arg(args, "undo_id").and_then(|u| u.trim().strip_prefix('u')?.parse().ok()).ok_or_else(none)?;
        let text = self.rec().undo_of(id).map_err(|e| failed(&e))?.ok_or_else(none)?;
        self.actions.plan_undo(id, &Undo::from_text(&text).ok_or_else(none)?)
    }

    /// `None` = the request was stopped. Without an answer it waits for as long as it takes; the
    /// model is unloaded meanwhile after the usual quiet time, or when another program needs it.
    fn ask_user(&mut self, request: i64, what: &str, question: String, cancel: &AtomicBool) -> Result<Option<bool>, String> {
        let mut q = Question::new(self.question_program.clone(), question);
        self.show_again.0.lock().unwrap_or_else(|p| p.into_inner()).take();
        q.open("")?;
        (self.emit)(Event::Approval(request, "open", what.to_string()));
        let start = Instant::now();
        let r = loop {
            if cancel.load(Ordering::Relaxed) {
                break None;
            }
            match q.listen() {
                Said::Yes => break Some(true),
                Said::No => break Some(false),
                Said::Closed => (self.emit)(Event::Approval(request, "closed", what.to_string())),
                Said::Nothing => {}
            }
            let again = self.show_again.0.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(token) = again {
                // An answer that came just now counts.
                match q.listen() {
                    Said::Yes => break Some(true),
                    Said::No => break Some(false),
                    _ => {}
                }
                q.close();
                let state = if q.open(&token).is_ok() { "open" } else { "closed" };
                (self.emit)(Event::Approval(request, state, what.to_string()));
            }
            if self.llama.running() {
                if self.cfg.unload_after_minutes > 0 && start.elapsed() > Duration::from_secs(60 * self.cfg.unload_after_minutes) {
                    self.llama.stop();
                } else if start.elapsed() > KEEP_IDLE {
                    self.give_way_after(KEEP_IDLE);
                }
            }
        };
        q.close();
        (self.emit)(Event::Approval(request, "answered", what.to_string()));
        Ok(r)
    }

    /// An undo that the user started in the history. It asks too: any program can call it.
    fn undo(&mut self, job: &Job, program: &str, change: i64, cancel: &AtomicBool) -> Result<End, Stop> {
        self.rec().run(job.id)?;
        let args = [("undo_id".to_string(), format!("u{change}"))];
        let d = self.change("undo.apply", &args, Asker { request: job.id, call: None, text: &job.text, program }, cancel)?;
        let end = |t: String| Ok(End { kind: "undo".into(), text: t });
        match (d.shown.changed, d.shown.error.as_deref()) {
            (Some(c), _) => end(format!("Undone: {c}.")),
            (_, Some("denied")) => end("You said no. Nothing was changed.".into()),
            (_, e) => {
                // The hint is written for the model; its first sentence says what happened.
                let h = d.shown.hint.unwrap_or_else(|| e.unwrap_or("it failed").to_string());
                let cut = [". Use ", ", or ask the user", " Tell the user", ". Tell the user", ". Use undo.find"].iter().filter_map(|x| h.find(x)).min().unwrap_or(h.len());
                Err(Stop::Error(format!("{}.", h[..cut].trim_end_matches('.'))))
            }
        }
    }

    /// The changes that can be undone, the newest first.
    fn undo_find(&self, args: &[(String, String)]) -> Result<Outcome, String> {
        let days = match arg(args, "since") {
            Some("today") => 1,
            Some("week") => 7,
            _ => 0,
        };
        let now = clock::now();
        let midnight = |t: i64| self.clock.minute(t).split(' ').next().unwrap_or("").to_string();
        let mut rows: Vec<_> = self.rec().changes(200)?;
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
    fn turn(&mut self, id: i64, n: u32, conv: &[Msg], cancel: &AtomicBool, until: Instant) -> Result<(i64, Turn), Stop> {
        let mut messages = native_messages(conv, &[]).0;
        messages[0] = format!("{{\"role\":\"system\",\"content\":{}}}", json_str(&if self.actions.guard.change_roots.is_empty() { format!("{SYSTEM_TEXT_NATIVE}\n{READ_ONLY}") } else { SYSTEM_TEXT_NATIVE.to_string() }));
        let body = format!(
            "{{\"messages\":[{}],\"tools\":[{}],\"parallel_tool_calls\":false,\"temperature\":0,\"seed\":{SEED},\"max_tokens\":{MAX_TOKENS},\"cache_prompt\":true,\"stream\":true}}",
            messages.join(","),
            self.tools.join(",")
        );
        let turn_id = self.rec().turn(id, n, &body)?;
        let (mut turn, mut sent) = (Turn::default(), None::<Instant>);
        let mut late = false;
        let r = stream::chat(self.llama.addr, &body, cancel, &mut turn, |t| {
            if Instant::now() > until {
                late = true;
                cancel.store(true, Ordering::Relaxed);
            }
            if !t.reasoning.is_empty() && sent.is_none_or(|s| s.elapsed() > THINKING_EVERY) {
                sent = Some(Instant::now());
                (self.emit)(Event::Step(id, n, "thinking", t.reasoning.clone()));
            }
        });
        if !turn.reasoning.is_empty() {
            (self.emit)(Event::Step(id, n, "thinking", turn.reasoning.clone()));
        }
        let error = match &r {
            Ok(()) => None,
            Err(StreamError::Cancelled) => Some(if late { "time limit" } else { "cancelled" }.to_string()),
            Err(StreamError::Failed(e)) => Some(e.clone()),
        };
        self.rec().turn_end(turn_id, &turn, &turn.call_text(), error.as_deref())?;
        match r {
            Ok(()) => Ok((turn_id, turn)),
            Err(StreamError::Cancelled) if late => Err(Stop::Late),
            Err(StreamError::Cancelled) => Err(Stop::Cancelled),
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

    fn remember(&mut self, call: &parse::Call, out: &Outcome) {
        let result = if out.ok { out.undo.as_ref().map_or("ok".to_string(), |u| format!("ok, undo={u}")) } else { format!("error={}", out.error.as_deref().unwrap_or("")) };
        let args = Ordered(call.args.iter().map(|(k, v)| (k.clone(), Scalar::Text(v.chars().take(80).collect()))).collect());
        self.last_actions.insert(0, LastAction::Agent(AgentAction { t: self.clock.hm(clock::now()), who: "agent".into(), action: call.action.clone(), args, result }));
        self.last_actions.truncate(5);
    }
}

/// The specs are part of the program, so it runs without the repo.
pub fn vocab() -> Result<Vocab, String> {
    Vocab::from_texts(include_str!("../../../training/vocab/01-action-vocabulary.md"), include_str!("../../../training/vocab/07-about-texts.md"))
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

fn args_json(args: &[(String, String)]) -> String {
    format!("{{{}}}", args.iter().map(|(k, v)| format!("{}:{}", json_str(k), json_str(v))).collect::<Vec<_>>().join(","))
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
        "files.create" => "Create",
        "docs.create" => "Create a document",
        "docs.export" => "Export a document",
        "files.write" => "Write file",
        "files.edit" => "Change text in a file",
        "files.move" => "Move",
        "files.copy" => "Copy",
        "files.compress" => "Pack",
        "files.extract" => "Unpack",
        "files.delete" => "Move to the trash",
        "undo.find" => "Look for changes to undo",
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
            let line = |r: &Ordered<Scalar>| match r.get("path").or(r.get("name")) {
                Some(x) => x.to_string(),
                None => r.0.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "),
            };
            let mut s = r.iter().take(SHOWN_ROWS).map(line).collect::<Vec<_>>().join("\n");
            let rest = r.len().saturating_sub(SHOWN_ROWS) as i64 + o.more.map_or(0, |m| m as i64);
            if rest > 0 {
                s += &format!("\nand {rest} more");
            }
            s
        }
        (_, Some(t), _) => format!("{} lines read{more}", t.lines().count()),
        _ => o.changed.as_ref().map_or("Done".into(), |c| format!("Done: {c}")),
    }
}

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
    fn offered_tools_exist() {
        let v = vocab().unwrap();
        assert!(offered(true, true).iter().all(|n| v.actions.contains_key(*n)));
        assert!(offered(true, true).is_sorted() && offered(false, false).iter().all(|n| offered(true, true).contains(n)));
        // What the list calls a change is what 01 calls one.
        for n in offered(true, true) {
            let k = v.actions[n].kind.as_str();
            assert_eq!(is_change(n), k.starts_with("change") || k == "risky", "{n}: {k}");
        }
    }
}
