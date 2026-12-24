//! One request from start to end: state summary, model turns, read actions, answer. Everything goes
//! into the record as it happens (D63).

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

use crate::actions::{Actions, OFFERED, err};
use crate::clock::{self, Clock};
use crate::config::Config;
use crate::llama::{self, Llama, LoadError};
use crate::queue::Job;
use crate::record::Record;

const SEED: u32 = 1;
const MAX_TOKENS: u32 = 2048;
const CUT: &str = "(Cut short: the answer reached the length limit.)";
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
/// Added to the system text while no action changes anything. Without it the model may ask "should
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
    tools: Vec<String>,
    actions: Actions,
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
    pub fn new(cfg: Config, actions: Actions, record: Arc<Mutex<Record>>, emit: Emit) -> Result<Agent, String> {
        let vocab = vocab()?;
        let tools = OFFERED.iter().map(|n| render::tool_schema(n, &vocab).ok_or(format!("`{n}` is not in the vocabulary"))).collect::<Result<_, _>>()?;
        let llama = Llama::new(cfg.port);
        Ok(Agent { cfg, vocab, tools, actions, clock: Clock::new()?, record, llama, emit, open: Vec::new(), last_actions: Vec::new(), last_used: Instant::now(), loaded: Instant::now(), looked: Instant::now(), state: "off", said: ("off", String::new()) })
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
    pub fn handle(&mut self, job: &Job, cancel: &AtomicBool, free: impl FnOnce(bool, bool)) {
        let id = job.id;
        let r = self.request(job, cancel);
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
        free(kind == "ask", self.state == "failed");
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

    fn request(&mut self, job: &Job, cancel: &AtomicBool) -> Result<End, Stop> {
        let (id, text) = (job.id, &job.text);
        self.rec().run(id)?;
        let state = render::state_block(&self.state_summary());
        self.rec().input(id, &state, &format!("[{}]", self.tools.join(",")))?;
        self.load(cancel).map_err(|e| match e {
            LoadError::Failed(e) => Stop::Error(e),
            _ => Stop::Cancelled,
        })?;
        self.set_state("busy", "");
        let until = Instant::now() + Duration::from_secs(self.cfg.max_seconds);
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
        // Each call with the place of its result in `conv`.
        let mut made: Vec<(String, Vec<(String, String)>, usize)> = Vec::new();
        let mut bad = 0;
        for n in 1..=self.cfg.max_steps {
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
            let offered: Vec<String> = OFFERED.iter().map(|s| s.to_string()).collect();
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
            // A call whose result was taken out may be made again.
            let same = made.iter().filter(|(a, b, at)| *a == call.action && *b == call.args && !is_cleared(&conv[*at])).count();
            if same == 2 {
                self.rec().call_end(call_id, "stopped: repeated call", "", "")?;
                return Ok(End { kind: "stopped".into(), text: "I stopped, because the model repeated the same step.".into() });
            }
            (self.emit)(Event::Step(id, n, "call", describe(&call.action, &self.actions.with_paths(&call.args))));
            let (out, full, policy) = if same == 1 {
                (err("failed", Some("You already made this call. Use its result above and answer the user.")), String::new(), "not run: repeated call")
            } else {
                let d = self.actions.run(&call.action, &call.args);
                (d.shown, d.full, d.policy)
            };
            made.push((call.action.clone(), call.args.clone(), conv.len()));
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

    /// One model turn. The exact body is recorded before it is sent.
    fn turn(&mut self, id: i64, n: u32, conv: &[Msg], cancel: &AtomicBool, until: Instant) -> Result<(i64, Turn), Stop> {
        let mut messages = native_messages(conv, &[]).0;
        messages[0] = format!("{{\"role\":\"system\",\"content\":{}}}", json_str(&format!("{SYSTEM_TEXT_NATIVE}\n{READ_ONLY}")));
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
        let result = if out.ok { "ok".to_string() } else { format!("error={}", out.error.as_deref().unwrap_or("")) };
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
        a => a,
    };
    let args: Vec<String> = args.iter().map(|(k, v)| if v == "*" { "everything".into() } else { format!("{k} {v}") }).collect();
    if args.is_empty() { what.to_string() } else { format!("{what}: {}", args.join(", ")) }
}

fn summary(o: &Outcome) -> String {
    let more = o.more.map(|m| format!(", {m} more")).unwrap_or_default();
    match (&o.data, &o.text, o.error.as_deref()) {
        (_, _, Some("not_found")) => "Nothing found".into(),
        (_, _, Some("blocked")) => "Blocked: the assistant may not read this".into(),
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
        _ => "Done".into(),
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
        assert!(OFFERED.iter().all(|n| v.actions.contains_key(*n)));
    }
}
