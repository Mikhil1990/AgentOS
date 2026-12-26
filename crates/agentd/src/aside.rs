//! Changes run beside the model (D72). Each has a small thread that lines up for its files, asks
//! the user, does the change and writes it down. The request steps aside meanwhile, so another one
//! can use the model; with the answer it goes back into the queue, before all others.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agentos_core::render::{self, Format};

use crate::actions::{Actions, Done, arg, err, is_change, plain};
use crate::agent::{End, Event, Stop, args_json};
use crate::guard::Wish;
use crate::approval::{self, Question, Said};
use crate::changes::{Op, Plan, Undo, failed, full, row, visible};
use crate::claude;
use crate::locks::Locks;
use crate::look::Look;
use crate::queue::{Job, Queue};
use crate::runs;
use crate::record::Record;
use crate::runs::why;
use crate::signer::Signer;
use crate::vault::Vault;
use crate::workflows::Store;

/// The model wrote a new text from an old reading of the file.
pub const STALE: &str = "not run: the file changed after it was read";
/// The user said yes, and something may be different now all the same.
pub const FAILED: &str = "ask: yes, but it failed";
/// The user said "Allow all" earlier in this request (D98).
pub const ALL: &str = "ask: not again, all is allowed";
pub const ALL_FAILED: &str = "ask: not again, all is allowed, but it failed";
/// Not an action: what a request did so far, for Claude, who does a part of it (D112).
pub const SO_FAR: &str = "steps so far";
/// Nor this: what the local model answered earlier in the thread, for Claude (D113).
pub const EARLIER: &str = "earlier answers";
/// The cards of a request that waits because it is stuck, or because the user paused it.
pub const STUCK: &str = "stuck";
pub const PAUSED: &str = "paused";
/// So many wait like this. One more ends the oldest.
pub const MAX_HELD: usize = 3;
/// Stands beside the button for it.
const ALL_MEANS: &str = "“Allow all” holds until this request ends. Clicks, forms, files, mails and texts sent to Anthropic then go on without a question, also where there is no undo. Only a new folder, your saved password, a secret value for a new site, a box that confirms something in your name, and the button that sends a form still ask.";
const LOOK: Duration = Duration::from_millis(50);

/// What the agent thread and the change threads share.
pub struct Hub {
    pub queue: Arc<Mutex<Queue>>,
    pub record: Arc<Mutex<Record>>,
    pub events: Sender<Event>,
    /// Tells the agent thread to look into the queue.
    pub look: Box<dyn Fn() + Send + Sync>,
    pub desk: Desk,
    pub asks: Asks,
    pub locks: Locks,
    /// The question window, and where old versions of files are kept.
    pub question_program: PathBuf,
    pub backups: PathBuf,
    /// What Claude has taught (D85).
    pub workflows: Store,
    pub style: Look,
    pub signer: Signer,
    /// The saved values of the user (D104).
    pub vault: Arc<Vault>,
    /// Ways that can be saved as a workflow when the user says so (D113), by their request. They are gone with the service.
    pub offers: Mutex<Vec<Offer>>,
}

/// Writes the workflow: true = as a new version of the one that helped.
pub type Save = Box<dyn FnOnce(bool) + Send>;
pub type Offer = (i64, Save);

/// The files that a request has read, each as it was then.
pub type Reads = Arc<Mutex<HashMap<PathBuf, String>>>;

/// Changes with every new content or replacement, without reading the file.
pub fn version(p: &Path) -> String {
    std::fs::metadata(p).map_or(String::new(), |m| format!("{}:{}:{}.{}", m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

/// One change that a request wants.
pub struct Work {
    pub request: i64,
    /// Empty for an undo from the history.
    pub call: Option<i64>,
    pub action: String,
    pub args: Vec<(String, String)>,
    /// Of the text, only what the user wrote for this request.
    pub words: String,
    pub text: String,
    pub program: String,
    pub cancel: Arc<AtomicBool>,
    pub actions: Actions,
    pub reads: Reads,
    /// Shared with the request: after a "no" to a folder it may not ask for another one.
    pub no_folder: Arc<AtomicBool>,
    /// For a request of Claude: a private result needs a yes before it goes there (D91).
    pub sent: Option<Sent>,
    /// Why this page is opened without a question.
    pub free: Option<&'static str>,
    /// Buttons that may have sent something before the request broke off (D103).
    pub pressed: Arc<Vec<String>>,
    /// True after "Allow all", for the rest of the request. None = that is not offered.
    pub all: Option<Arc<AtomicBool>>,
    /// Claude does only one page of this request, so the page after it is not sent.
    pub part: bool,
}

/// The texts that the user was asked about in one request, and whether each may go to Claude.
pub type Sent = Arc<Mutex<HashMap<String, bool>>>;

impl Work {
    fn all_allowed(&self) -> bool {
        self.all.as_ref().is_some_and(|a| a.load(Ordering::Relaxed))
    }
}

pub enum News {
    /// It takes longer: it waits for a file or for the user.
    Waits,
    Done(Result<Done, Stop>),
}

pub fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---------- the questions to the user ----------

/// All that waits for the user or for a file. One question window is open at a time: a second one
/// could appear under the mouse just when the user clicks.
#[derive(Default)]
pub struct Desk(Mutex<Vec<Seat>>);

struct Seat {
    request: i64,
    /// `locked` (another change to the same file is not over), `waiting` (another question is
    /// open), `open`, `closed` (the user closed the window without an answer).
    state: &'static str,
    what: String,
    /// The user wants to see it: a token for the focus.
    show: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Turn {
    Nothing,
    Open(String),
    /// The user wants to see another one first.
    Yield,
}

impl Desk {
    fn sit(&self, request: i64, what: &str, state: &'static str) {
        let mut l = guard(&self.0);
        match l.iter_mut().find(|s| s.request == request) {
            Some(s) => (s.state, s.what) = (state, what.to_string()),
            None => l.push(Seat { request, state, what: what.to_string(), show: None }),
        }
    }

    /// False when there was none.
    fn leave(&self, request: i64) -> bool {
        let mut l = guard(&self.0);
        let n = l.len();
        l.retain(|s| s.request != request);
        l.len() < n
    }

    fn turn(&self, request: i64) -> Turn {
        let mut l = guard(&self.0);
        let Some(me) = l.iter().position(|s| s.request == request) else { return Turn::Nothing };
        let wanted = l.iter().position(|s| s.show.is_some() && s.state != "locked");
        let open = l.iter().position(|s| s.state == "open");
        let next = match (open, wanted) {
            (Some(o), Some(w)) if o == me && w != me => return Turn::Yield,
            (Some(o), _) if o != me => return Turn::Nothing,
            (Some(_), None) => return Turn::Nothing,
            (_, Some(w)) => Some(w),
            (None, None) => l.iter().position(|s| s.state == "waiting"),
        };
        if next != Some(me) {
            return Turn::Nothing;
        }
        l[me].state = "open";
        Turn::Open(l[me].show.take().unwrap_or_default())
    }

    /// Opens the window of a question, again or before the others; 0 = the one that is open or
    /// was closed. False when there is none.
    pub fn show(&self, request: i64, token: &str) -> bool {
        let mut l = guard(&self.0);
        let i = match request {
            0 => ["open", "closed", "waiting"].iter().find_map(|w| l.iter().position(|s| s.state == *w)),
            r => l.iter().position(|s| s.request == r && s.state != "locked"),
        };
        let Some(i) = i else { return false };
        // The last wish counts.
        l.iter_mut().for_each(|s| s.show = None);
        l[i].show = Some(token.to_string());
        true
    }

    /// Request, state and what is asked: the open or closed one first.
    pub fn list(&self) -> Vec<(i64, String, String)> {
        let l = guard(&self.0);
        let mut v: Vec<_> = l.iter().map(|s| (s.request, s.state.to_string(), s.what.clone())).collect();
        v.sort_by_key(|s| ["open", "closed", "waiting"].iter().position(|w| *w == s.1).unwrap_or(9));
        v
    }
}

// ---------- what a model asks the user in words (D87) ----------

/// The open questions, one at most of each request. They are answered in the main window, and an
/// answer only goes to the model as text: it allows nothing. A yes to a change comes from `Desk` alone.
#[derive(Default)]
pub struct Asks(Mutex<Vec<Ask>>);

struct Ask {
    request: i64,
    /// The numbers of its questions in the record.
    rows: Vec<i64>,
    card: Card,
    /// Leads to the request that asked, so to the same model.
    out: Sender<Vec<Answer>>,
    /// Only of a request that is stuck or paused: how it ends when it does not go on, and its page.
    held: Option<(End, String)>,
}

/// What stands on one card.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// `model` = the local model asks, `claude` = Claude asks, `saved` = the service asks what a saved
    /// workflow needs (D89). Answers to the last two can be kept. `secret` = the window writes the answer into the
    /// keyring itself, under the key that stands in place of the choices; `vault` = which of two values is right (D104).
    /// `model:key` and `claude:key` = the answer is saved in My data under that key.
    pub kind: String,
    /// Each with its choices.
    pub questions: Vec<(String, Vec<String>)>,
}

/// The user's words, and whether to use them always. Empty = "You decide"; on a `saved` card "It is in
/// my request".
pub type Answer = (String, bool);

impl Asks {
    pub fn list(&self) -> Vec<(i64, Card)> {
        guard(&self.0).iter().map(|a| (a.request, a.card.clone())).collect()
    }
}

// ---------- the changes ----------

impl Hub {
    fn rec(&self) -> MutexGuard<'_, Record> {
        guard(&self.record)
    }

    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }

    /// Tells the programs where their requests stand.
    pub fn tell(&self, q: &Queue) {
        for (id, before) in q.order() {
            self.emit(Event::Queued(id, before));
        }
    }

    /// Writes the end of a request down. Returns the kind and what the window shows.
    pub fn save(&self, id: i64, r: Result<End, Stop>, max_seconds: u64) -> (String, String) {
        let why = match &r {
            Ok(e) => e.why,
            Err(Stop::Late) => why::TIME,
            Err(Stop::Cancelled | Stop::Paused) => why::STOPPED,
            Err(Stop::Error(_)) => why::FAILED,
        };
        if !why.is_empty()
            && let Err(e) = self.rec().why(id, why)
        {
            eprintln!("{e}");
        }
        let (kind, answer, error) = match r {
            Ok(e) => (e.kind, e.text, None),
            Err(Stop::Late) => ("stopped".to_string(), format!("I stopped, because this took longer than {max_seconds} seconds."), None),
            Err(Stop::Cancelled | Stop::Paused) => ("cancelled".to_string(), String::new(), None),
            Err(Stop::Error(e)) => ("error".to_string(), String::new(), Some(e)),
        };
        let saved = self.rec().end(id, &kind, &answer, error.as_deref());
        // Said by us from the record, because the model may say that it did something when it did
        // not. An undo from the history says it itself.
        if kind != "undo" && self.rec().changed_nothing(id).unwrap_or(false) {
            self.emit(Event::Step(id, 0, "files", "No file was changed.".into()));
        }
        let shown = match (error, saved) {
            (Some(e), _) => e,
            (None, Err(e)) => format!("{answer}\n\n(This request was not recorded: {e})"),
            (None, Ok(())) => answer,
        };
        (kind, shown)
    }

    /// The running request asks the user and steps aside. The answer comes through the channel.
    pub fn ask(&self, job: &Job, call: i64, card: Card) -> Result<Receiver<Vec<Answer>>, Stop> {
        let (out, answer) = channel();
        let mut q = guard(&self.queue);
        // A stop that came just now would find no one who looks at its sign.
        if job.cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let rows = card.questions.iter().map(|(t, o)| self.rec().question(job.id, call, t, &o.join(" | "))).collect::<Result<_, _>>()?;
        q.step_aside();
        guard(&self.asks.0).push(Ask { request: job.id, rows, card: card.clone(), out, held: None });
        self.tell(&q);
        self.emit(Event::Asks(job.id, card));
        Ok(answer)
    }

    /// One answer to each question of the card. False when this request asks nothing.
    pub fn answer(&self, request: i64, answers: Vec<Answer>) -> Result<bool, String> {
        {
            let mut q = guard(&self.queue);
            let mut l = guard(&self.asks.0);
            let Some(i) = l.iter().position(|a| a.request == request && a.held.is_none()) else { return Ok(false) };
            let secret = l[i].card.kind == "secret";
            // A secret value itself never comes this way; only that it was saved.
            let key = l[i].card.questions.first().and_then(|q| q.1.first()).cloned().unwrap_or_default();
            let answers: Vec<Answer> = answers.into_iter().map(|(t, k)| (if secret && !t.is_empty() { format!("{}{key}", crate::vault::WORD) } else { self.vault.hide(&t) }, k && !secret)).collect();
            if answers.len() != l[i].rows.len() {
                return Err(format!("this card has {} questions", l[i].rows.len()));
            }
            for (row, (text, kept)) in l[i].rows.iter().zip(&answers) {
                self.rec().question_end(*row, text, *kept && !text.is_empty() && l[i].card.kind != "model")?;
            }
            let _ = l.remove(i).out.send(answers);
            q.back(request);
            // Try the model again, if it failed before.
            q.go_on();
            self.tell(&q);
        }
        (self.look)();
        Ok(true)
    }

    /// The running request is stuck, or the user paused it: it waits, and with it its page and its conversation.
    /// `end` = how it ends when it does not go on.
    pub fn hold(&self, job: &Job, end: End, why: &'static str, page: String) -> Result<Receiver<Vec<Answer>>, Stop> {
        let (out, answer) = channel();
        let kind = if why == why::PAUSED { PAUSED } else { STUCK };
        let card = Card { kind: kind.into(), questions: vec![(end.text.clone(), vec![why.into()])] };
        let old = {
            let mut q = guard(&self.queue);
            if job.cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            self.rec().event(Some(job.id), runs::HELD, why)?;
            q.hold();
            let mut l = guard(&self.asks.0);
            l.push(Ask { request: job.id, rows: vec![], card: card.clone(), out, held: Some((end, page)) });
            self.tell(&q);
            let held: Vec<i64> = l.iter().filter(|a| a.held.is_some()).map(|a| a.request).collect();
            (held.len() > MAX_HELD).then(|| held[0])
        };
        self.emit(Event::Asks(job.id, card));
        if let Some(id) = old {
            self.let_go(id, true);
        }
        Ok(answer)
    }

    /// Ends a request that is stuck or paused, as it ends without the user. `more` = newer ones took its place, so
    /// it can go on later. False when it does not wait like this.
    pub fn let_go(&self, request: i64, more: bool) -> bool {
        let held = {
            let _q = guard(&self.queue);
            let mut l = guard(&self.asks.0);
            l.iter().position(|a| a.request == request && a.held.is_some()).and_then(|i| l.remove(i).held)
        };
        let Some((mut end, _)) = held else { return false };
        if more {
            end.kind = "stopped".into();
            end.text = format!("{} It waited for you, but {MAX_HELD} newer ones wait too.", end.text).trim().into();
        }
        self.end_aside(request, Ok(end));
        true
    }

    /// The user says how a request goes on that is stuck or paused: `told` with the words, `claude`, or `myself`.
    /// It is no yes to anything else. False when it does not wait like this.
    pub fn fix(&self, request: i64, how: &str, text: &str) -> Result<bool, String> {
        {
            let mut q = guard(&self.queue);
            let mut l = guard(&self.asks.0);
            let Some(i) = l.iter().position(|a| a.request == request && a.held.is_some()) else { return Ok(false) };
            let page = l[i].held.as_ref().map(|h| h.1.clone()).unwrap_or_default();
            let text = self.vault.hide(text);
            self.rec().fixed(request, how, &text, &page)?;
            if how == "told" {
                self.emit(Event::Step(request, 0, "told", text.clone()));
            }
            let _ = l.remove(i).out.send(vec![(how.into(), false), (text, false)]);
            q.back(request);
            q.go_on();
            self.tell(&q);
        }
        (self.look)();
        Ok(true)
    }

    /// Stops a request that waits for an answer. False when it does not.
    pub fn stop_ask(&self, request: i64) -> bool {
        // The model gave up with an answer: that is its end.
        if guard(&self.asks.0).iter().any(|a| a.request == request && a.held.as_ref().is_some_and(|h| h.0.kind == "reply")) {
            return self.let_go(request, false);
        }
        let found = {
            // With the queue, as in `answer`: only one of the two gets the question.
            let _q = guard(&self.queue);
            let mut l = guard(&self.asks.0);
            l.iter().position(|a| a.request == request).map(|i| l.remove(i)).is_some()
        };
        if found {
            self.end_aside(request, Err(Stop::Cancelled));
        }
        found
    }

    /// Ends a request that stepped aside, without the agent thread.
    fn end_aside(&self, id: i64, r: Result<End, Stop>) {
        let (kind, shown) = self.save(id, r, 0);
        {
            let mut q = guard(&self.queue);
            q.leave(id);
            self.tell(&q);
        }
        self.emit(Event::Finished(id, kind, shown));
        // There may be room for one that was held back.
        (self.look)();
    }

    fn safely(&self, w: &Work, waits: &dyn Fn()) -> Result<Done, Stop> {
        let r = catch_unwind(AssertUnwindSafe(|| self.change(w, waits).and_then(|mut d| {
            // Before the question to the user, so that it shows exactly what is sent.
            self.vault.clean(&mut d.shown);
            self.release(w, d, waits)
        })));
        if self.desk.leave(w.request) {
            self.emit(Event::Approval(w.request, "answered", String::new()));
        }
        r.unwrap_or_else(|_| Err(Stop::Error("The service made a mistake during this change. Please check the file.".into())))
    }

    /// The change of a request. The result comes through `out`; when the request has stepped aside
    /// by then, it also goes back into the queue, or ends here if it was stopped.
    pub fn start(self: &Arc<Self>, w: Work, out: Sender<News>) {
        let hub = self.clone();
        std::thread::spawn(move || {
            let waits = || {
                let _ = out.send(News::Waits);
            };
            let r = hub.safely(&w, &waits);
            let mut q = guard(&hub.queue);
            if let (true, Err(stop)) = (q.is_aside(w.request), &r) {
                let stop = stop.clone();
                drop(q);
                return hub.end_aside(w.request, Err(stop));
            }
            // Under the lock of the queue, so that the agent thread sees both or none.
            let _ = out.send(News::Done(r));
            if q.back(w.request) {
                let _ = hub.rec().event(Some(w.request), "goes on", &w.action);
                hub.tell(&q);
                drop(q);
                (hub.look)();
            }
        });
    }

    /// An undo that the user started in the history. It asks too: any program can call it. It
    /// needs no model, so it is over when this thread is.
    pub fn start_undo(self: &Arc<Self>, job: &Job, change: i64, program: String, actions: Actions) {
        {
            let mut q = guard(&self.queue);
            q.step_aside();
            self.tell(&q);
        }
        let args = vec![("undo_id".to_string(), format!("u{change}"))];
        let w = Work { request: job.id, call: None, action: "undo.apply".into(), args, text: job.text.clone(), words: job.text.clone(), program, cancel: job.cancel.clone(), actions, reads: Reads::default(), no_folder: Arc::default(), sent: None, free: None, pressed: Arc::default(), all: None, part: false };
        let hub = self.clone();
        std::thread::spawn(move || {
            let r = hub.safely(&w, &|| {}).and_then(|d| match (d.shown.changed, d.shown.error.as_deref()) {
                (Some(c), _) => Ok(End { kind: "undo".into(), text: format!("Undone: {c}."), why: "" }),
                (_, Some("denied")) => Ok(End { kind: "undo".into(), text: "You said no. Nothing was changed.".into(), why: "" }),
                (_, e) => {
                    // The hint is written for the model; its first sentence says what happened.
                    let h = d.shown.hint.unwrap_or_else(|| e.unwrap_or("it failed").to_string());
                    let cut = [". Use ", ", or ask the user", " Tell the user", ". Tell the user", ". Use undo.find"].iter().filter_map(|x| h.find(x)).min().unwrap_or(h.len());
                    Err(Stop::Error(format!("{}.", h[..cut].trim_end_matches('.'))))
                }
            });
            hub.end_aside(w.request, r);
        });
    }

    /// Asks the user for a folder (D90). `Err` holds the answer to the model when it is not allowed.
    fn let_in(&self, w: &Work, wish: &Wish, waits: &dyn Fn()) -> Result<Result<(), Done>, Stop> {
        let (id, place) = (w.request, w.actions.shown(&wish.folder, true));
        let no = |policy, hint: &str| Ok(Err(Done { policy, ..plain(err("denied", Some(hint))) }));
        let (title, means) = if wish.change {
            ("Let AgentOS change files in this folder?", "AgentOS may read all files in it and in its subfolders. Before each change it still asks you.")
        } else {
            ("Let AgentOS read this folder?", "AgentOS may read all files in it and in its subfolders, without another question. It may not change them.")
        };
        let rows = [row("Folder", full(&wish.folder)), row("This means", means), row("Not included", "Hidden files, and what looks like a password or a key."), row("How long", "Until you remove the folder in Settings.")];
        // Before the request, so that no text in it can take this line's place.
        let question = format!("Q\tAllow this folder? Closing the window is not an answer.\n{}", approval::text(title, &rows, &[], &w.text, &w.program));
        let kind = if wish.change { "change" } else { "read" };
        self.rec().event(Some(id), &format!("folder asked: {kind}"), &question)?;
        waits();
        let what = format!("{} {place}", if wish.change { "Change files in" } else { "Read" });
        let said = match self.ask_user(id, &what, question, &w.cancel, None) {
            Err(e) => {
                self.rec().event(Some(id), "folder not asked", &e)?;
                return no("ask: no question window", "The user could not be asked for this folder. Tell the user.");
            }
            Ok(None) => return Err(Stop::Cancelled),
            Ok(Some(yes)) => yes,
        };
        self.rec().event(Some(id), &format!("folder {}: {kind}", if said { "allowed" } else { "denied" }), &place)?;
        if !said {
            w.no_folder.store(true, Ordering::Relaxed);
            self.emit(Event::Step(id, 0, "note", format!("You did not allow the folder {place}")));
            return no("ask: no to the folder", if wish.change { "The user did not allow changes in this folder. Nothing was changed. Tell the user." } else { "The user did not allow reading this folder. Tell the user." });
        }
        if let Err(e) = w.actions.guard.allow(wish) {
            self.rec().event(Some(id), "folder not kept", &e)?;
            self.emit(Event::Step(id, 0, "note", format!("The folder {place} could not be saved: {e}")));
            return Ok(Ok(()));
        }
        self.emit(Event::Step(id, 0, "note", format!("You allowed the folder {place}: {}", if wish.change { "I may read and change files there" } else { "I may read files there" })));
        Ok(Ok(()))
    }

    /// What Claude gets of a private result: the exact text after a yes, else only that there is none.
    /// A change needed its own yes, so of it Claude hears only that it was made.
    fn release(&self, w: &Work, mut d: Done, waits: &dyn Fn()) -> Result<Done, Stop> {
        let Some(sent) = w.sent.as_ref().filter(|_| claude::private(&w.action)) else { return Ok(d) };
        // A page of the second browser, which has no login (D93).
        if w.actions.is_public(&w.action, &w.args) {
            d.to_claude = Some(d.shown.clone());
            return Ok(d);
        }
        // That there is no event says when the user is free, so it needs the yes too.
        let nothing = w.action == "calendar.find" && d.shown.error.as_deref() == Some("not_found");
        let page = claude::has_page(&w.action, &d.shown);
        // Without a yes to the text of a page Claude still hears that the step itself was done.
        let mut without = if (!d.shown.ok && !nothing) || is_change(&w.action) { if d.shown.ok { claude::made(&w.action, &d.shown) } else { claude::bare(&w.action, &d.shown) } } else { claude::refused(&w.action) };
        if ((!d.shown.ok && !nothing) || is_change(&w.action)) && !page {
            d.to_claude = Some(without);
            return Ok(d);
        }
        // Claude's part ends with its page, so the next one stays here, and nobody is asked for it.
        if w.part && page && !guard(&w.actions.trail).led.is_empty() {
            without.hint = None;
            d.to_claude = Some(without);
            return Ok(d);
        }
        let exact = render::result_text(&d.shown, &crate::agent::vocab()?, Format::B)?;
        let text = claude::readable(&d.shown);
        // What the window cannot show whole is not sent.
        if visible(&text, true).chars().count() > approval::MAX_TEXT {
            d.to_claude = Some(if page { without } else { err("invalid_arg", Some("This is too long for one question to the user. Read a smaller part.")) });
            return Ok(d);
        }
        let known = guard(sent).get(&exact).copied();
        let yes = match known {
            Some(yes) => yes,
            None => {
                let args = w.actions.with_paths(&w.args);
                let mail = w.action.starts_with("email.");
                let place = match ["file", "folder", "message"].iter().find_map(|k| arg(&args, k)) {
                    _ if w.action == SO_FAR => "what this request did so far, with your answers and the names of your saved data".into(),
                    _ if w.action == EARLIER => "the answers of the local model earlier in this request".into(),
                    Some(p) if w.action == "email.get" => format!("your mail {p}"),
                    Some(p) if mail => format!("your mail ({p})"),
                    Some(p) => p.to_string(),
                    None if page => "the web page after this step".into(),
                    None if w.action == "vault.get" => format!("My data, {}", arg(&args, "key").unwrap_or("")),
                    None if w.action == "tabs.get" => format!("the web page {}", arg(&args, "tab").unwrap_or("")),
                    None if mail => "your mail (inbox)".into(),
                    None if w.action == "calendar.find" => "your calendar".into(),
                    None => "your files".into(),
                };
                let from = match arg(&args, "query").filter(|q| !q.trim().is_empty()) {
                    Some(q) => format!("the search for “{q}” in {place}"),
                    None if w.action == "email.find" => format!("the list of {place}"),
                    None => place,
                };
                let part: Vec<_> = args.iter().filter(|(k, _)| ![SO_FAR, EARLIER].contains(&w.action.as_str()) && !["file", "folder", "query", "message", "tab", "key"].contains(&k.as_str())).map(|(k, v)| format!("{k}: {v}")).collect();
                let mut rows = vec![row("From", visible(&from, false))];
                if !part.is_empty() {
                    rows.push(row("Part", visible(&part.join(", "), false)));
                }
                rows.push(row("Goes to", "Claude, a service of Anthropic, for this request. Without your yes it only hears that you refused."));
                let question = format!("Q\tSend this text? Closing the window is not an answer.\nY\tSend\nN\tDo not send\n{}", approval::text("Send this to Anthropic?", &rows, &[("The exact text".to_string(), text)], &w.text, &w.program));
                let id = self.rec().release(w.request, w.call, &from, &exact)?;
                waits();
                let free = w.all_allowed();
                let yes = match self.ask_step(w, &format!("Send to Anthropic: {from}"), question, false) {
                    Err(e) => {
                        self.rec().event(Some(w.request), "release not asked", &e)?;
                        d.to_claude = Some(without);
                        return Ok(d);
                    }
                    Ok(None) => return Err(Stop::Cancelled),
                    Ok(Some(yes)) => yes,
                };
                self.rec().release_end(id, yes)?;
                guard(sent).insert(exact, yes);
                self.emit(Event::Step(w.request, 0, "note", format!("{}: {from}", if free { "Sent to Anthropic, because you allowed all" } else if yes { "You sent this to Anthropic" } else { "You did not send this to Anthropic" })));
                yes
            }
        };
        d.to_claude = Some(if yes { d.shown.clone() } else { without });
        Ok(d)
    }

    /// The plan of a change. A folder that it needs is asked for first, each once.
    fn first_plan(&self, w: &Work, waits: &dyn Fn()) -> Result<Result<Plan, Done>, Stop> {
        let mut asked = Vec::new();
        loop {
            match self.plan(w) {
                Err(Done { wish: Some(wish), .. }) if !asked.contains(&wish) && !w.no_folder.load(Ordering::Relaxed) => {
                    if let Err(no) = self.let_in(w, &wish, waits)? {
                        return Ok(Err(no));
                    }
                    asked.push(wish);
                }
                r => return Ok(r),
            }
        }
    }

    /// A reading call: in a folder that is not allowed yet, or for Claude.
    fn read(&self, w: &Work, waits: &dyn Fn()) -> Result<Done, Stop> {
        let mut a = w.actions.twin()?;
        let may_ask = !w.no_folder.load(Ordering::Relaxed);
        let wish = a.wanted(&w.args).filter(|_| may_ask);
        if let Some(wish) = &wish
            && let Err(no) = self.let_in(w, wish, waits)?
        {
            return Ok(no);
        }
        // As it is before the reading: a change during it counts as later.
        let file = if w.action == "files.read" { a.guard.check(&a.resolve(arg(&w.args, "file").unwrap_or(""))).ok().map(|p| (version(&p), p)) } else { None };
        a.in_empty = w.actions.in_empty;
        let mut d = a.look(&w.words, &w.action, &w.args, may_ask);
        if let Some(why) = w.free.filter(|_| !d.policy.starts_with("blocked")) {
            d.policy = why;
        }
        if d.policy == "allow" && wish.is_some() {
            d.policy = "ask: yes to the folder";
        }
        if let Some((v, p)) = file.filter(|_| d.shown.ok) {
            guard(&w.reads).insert(p, v);
        }
        Ok(d)
    }

    /// Lines up, plans, asks the user, does it, and writes it into the history.
    fn change(&self, w: &Work, waits: &dyn Fn()) -> Result<Done, Stop> {
        if [SO_FAR, EARLIER].contains(&w.action.as_str()) {
            let mut d = plain(err("", None));
            (d.shown.ok, d.shown.error, d.shown.text) = (true, None, arg(&w.args, "text").map(str::to_string));
            return Ok(d);
        }
        if !is_change(&w.action) || w.free.is_some() {
            return self.read(w, waits);
        }
        let id = w.request;
        let (plan, _held) = loop {
            let over = self.locks.over();
            let plan = match self.first_plan(w, waits)? {
                Ok(p) => p,
                Err(d) => return Ok(d),
            };
            let held = self.locks.line_up(plan.places());
            if !held.mine() {
                waits();
                let what = format!("{}: {}", plan.title, plan.target);
                self.desk.sit(id, &what, "locked");
                self.emit(Event::Approval(id, "locked", what));
                while !held.mine() {
                    if w.cancel.load(Ordering::Relaxed) {
                        return Err(Stop::Cancelled);
                    }
                    std::thread::sleep(LOOK);
                }
            }
            if self.locks.over() == over {
                break (plan, held);
            }
            // Something was changed since we looked, so look again now that it is ours.
            match self.plan(w) {
                Ok(now) if now.places() == plan.places() => break (now, held),
                Ok(_) => {}
                Err(d) => return Ok(d),
            }
        };
        // A whole new text from an old reading would undo the other change without a word.
        if let (Op::Write { path, old: true, .. }, "files.write") = (&plan.op, w.action.as_str())
            && arg(&w.args, "mode") != Some("append")
            && guard(&w.reads).get(path).is_some_and(|v| *v != version(path))
        {
            return Ok(Done { policy: STALE, ..plain(err("conflict", Some("The file was changed after you read it. Read it again with files.read, then write the new text."))) });
        }
        // It may have worked before the request broke off, so this asks also after "Allow all".
        let once = plan.op.presses() || ["email.send", "calendar.create"].contains(&w.action.as_str());
        let again = once && w.pressed.contains(&plan.target);
        let mut rows = plan.rows.clone();
        if again {
            rows.insert(0, row("Careful", "This was pressed before in this request, and it may have worked. Say yes only if you know that nothing was sent."));
        }
        // The first time that this site gets this secret value. The yes is kept, for this site and this key.
        let new: Vec<_> = plan.op.secrets().into_iter().filter(|(h, k)| !self.vault.may(h, k)).collect();
        if let Some((host, _)) = new.first() {
            let keys: Vec<_> = new.iter().map(|n| n.1.as_str()).collect();
            rows.insert(0, row("Careful", visible(&format!("{host} gets a secret value of yours for the first time: {}. Say yes only if you trust this site with it. For this site I do not ask about it again.", keys.join(", ")), false)));
        }
        // Only the user can declare something, each time anew.
        let declared = plan.op.declares();
        if !declared.is_empty() {
            let l: Vec<_> = declared.iter().map(|d| format!("“{d}”")).collect();
            rows.insert(0, row("Careful", visible(&format!("This confirms in your name: {}", l.join(" and ")), false)));
        }
        let question = approval::text(&plan.title, &rows, &plan.texts, &w.text, &w.program);
        let secret = plan.op.gives_password() || again || !new.is_empty() || !declared.is_empty() || plan.op.sends();
        let (yes, no) = if w.all_allowed() && !secret { (ALL, ALL_FAILED) } else { ("ask: yes", FAILED) };
        let row = self.rec().change(id, w.call, &w.action, &args_json(&w.args), &plan.target, &question)?;
        waits();
        match self.ask_step(w, &format!("{}: {}", plan.title, plan.target), question, secret) {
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
        if !new.is_empty()
            && let Err(e) = self.vault.allow(&new)
        {
            self.rec().event(Some(id), "yes for a site not kept", &e)?;
        }
        self.rec().change_runs(row)?;
        if matches!(plan.op, Op::Web(_) | Op::Mail(_) | Op::Cal(_)) {
            // Has it changed since the question? An address to open cannot.
            let (mut d, undo) = match (self.plan(w), &plan.op) {
                (Ok(now), op) if now == plan => {
                    let mut a = w.actions.twin()?;
                    a.in_empty = w.actions.in_empty;
                    match op {
                        Op::Mail(m) => a.mail_do(m, &plan.changed),
                        Op::Cal(c) => a.calendar_do(c, &plan),
                        Op::Web(x) => (a.web(x, &plan.changed), None),
                        _ => (failed("this is a file"), None),
                    }
                }
                (Err(d), _) if d.policy.starts_with("blocked") => (d, None),
                (_, Op::Web(_)) => (plain(err("not_found", Some("The page changed while the question was open, so nothing was done. Read it again with tabs.get."))), None),
                _ => (plain(err("conflict", Some("Something changed while the question was open, or the server cannot be reached now. Nothing was done. Look again, or tell the user."))), None),
            };
            // The history is for the user: what was clicked, not its handle.
            let (state, text) = if d.shown.ok { ("done", format!("{}: {}", plan.title, plan.target)) } else { ("failed", d.shown.hint.clone().unwrap_or_default()) };
            self.rec().change_end(row, state, &text, undo.as_ref().map(Undo::to_text).as_deref())?;
            if d.shown.ok
                && let Some(u) = plan.op.ends()
            {
                self.rec().no_undo(&u)?;
            }
            d.shown.undo = undo.map(|_| format!("u{row}"));
            return Ok(Done { policy: if d.shown.ok { yes } else { no }, ..d });
        }
        // The yes was for what the question showed. Is it still the same?
        // What this request changes itself is not news to it. What another one changed before is.
        let mine: Vec<PathBuf> = guard(&w.reads).iter().filter(|(p, v)| plan.places().iter().any(|x| p.starts_with(x)) && **v == version(p)).map(|(p, _)| p.clone()).collect();
        let r = match self.plan(w) {
            Ok(now) if now == plan => w.actions.apply(&plan, &self.backups.join(row.to_string())),
            _ => Err("the files changed while the question was open".into()),
        };
        for p in mine.into_iter().filter(|_| r.is_ok()) {
            let v = version(&p);
            guard(&w.reads).insert(p, v);
        }
        match r {
            Err(e) => {
                self.rec().change_end(row, "failed", &e, None)?;
                Ok(Done { policy: no, ..failed(&e) })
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
                out.policy = yes;
                match saved {
                    Ok(()) => out.shown.undo = undo.map(|_| format!("u{row}")),
                    Err(e) => out.shown.hint = Some(format!("It was done, but it could not be written into the history, so it cannot be undone here ({e}). Tell the user.")),
                }
                Ok(out)
            }
        }
    }

    fn plan(&self, w: &Work) -> Result<Plan, Done> {
        if w.action != "undo.apply" {
            return w.actions.plan(&w.action, &w.args);
        }
        let none = || plain(err("not_found", Some("There is no such change that can be undone. Use undo.find, or tell the user.")));
        let id: i64 = arg(&w.args, "undo_id").and_then(|u| u.trim().strip_prefix('u')?.parse().ok()).ok_or_else(none)?;
        // The model only undoes changes of the program that asks. In the history the user can pick any.
        if w.call.is_some() && !self.rec().program_of(id).is_ok_and(|p| p == w.program) {
            return Err(none());
        }
        let text = self.rec().undo_of(id).map_err(|e| failed(&e))?.ok_or_else(none)?;
        w.actions.plan_undo(id, &Undo::from_text(&text).ok_or_else(none)?)
    }

    /// Asks for a step, unless the user has allowed all of this request (D98). `always`: this one asks all the same.
    fn ask_step(&self, w: &Work, what: &str, question: String, always: bool) -> Result<Option<bool>, String> {
        let done = w.all_allowed();
        if done && !always {
            if w.cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            self.rec().event(Some(w.request), "not asked: all allowed", what)?;
            return Ok(Some(true));
        }
        match &w.all {
            // One wrong click there would give a password or a secret value away, so it is not offered then.
            Some(all) if !done && !always => {
                let r = self.ask_user(w.request, what, format!("A\t{ALL_MEANS}\n{question}"), &w.cancel, Some(all))?;
                if w.all_allowed() {
                    self.rec().event(Some(w.request), "all allowed", what)?;
                    self.emit(Event::Step(w.request, 0, "note", "You allowed all steps of this request".into()));
                }
                Ok(r)
            }
            _ => self.ask_user(w.request, what, question, &w.cancel, None),
        }
    }

    /// `None` = the request was stopped. Without an answer it waits for as long as it takes.
    fn ask_user(&self, id: i64, what: &str, question: String, cancel: &AtomicBool, all: Option<&AtomicBool>) -> Result<Option<bool>, String> {
        let mut q = Question::new(self.question_program.clone(), self.vault.hide(&question));
        let mut said = "";
        let mut place = |state: &'static str| {
            if said != state {
                said = state;
                self.emit(Event::Approval(id, state, what.to_string()));
            }
        };
        self.desk.sit(id, what, "waiting");
        let (mut first, mut opened) = (true, false);
        let answer = |s: Said| match s {
            Said::Yes => Some(true),
            // Only where it was offered.
            Said::All => all.map(|a| {
                a.store(true, Ordering::Relaxed);
                true
            }),
            Said::No => Some(false),
            _ => None,
        };
        let r = loop {
            if cancel.load(Ordering::Relaxed) {
                break None;
            }
            let turn = self.desk.turn(id);
            if turn != Turn::Nothing && !first {
                // An answer that came just now counts.
                if let Some(a) = answer(q.listen()) {
                    break Some(a);
                }
                q.close();
            }
            match turn {
                Turn::Open(token) => match { q.dark = self.style.dark(); q.open(&token) } {
                    Ok(()) => {
                        opened = true;
                        place("open");
                    }
                    Err(e) if !opened => return Err(e),
                    Err(_) => {
                        self.desk.sit(id, what, "closed");
                        place("closed");
                    }
                },
                Turn::Yield => {
                    self.desk.sit(id, what, "waiting");
                    place("waiting");
                }
                Turn::Nothing if first => place("waiting"),
                Turn::Nothing => {}
            }
            first = false;
            let s = q.listen();
            let gone = matches!(s, Said::Closed | Said::All);
            if let Some(a) = answer(s) {
                break Some(a);
            }
            if gone {
                self.desk.sit(id, what, "closed");
                place("closed");
            }
        };
        q.close();
        if self.desk.leave(id) {
            self.emit(Event::Approval(id, "answered", what.to_string()));
        }
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_question_window_at_a_time() {
        let d = Desk::default();
        let open = |t: &str| Turn::Open(t.into());
        d.sit(1, "a", "waiting");
        d.sit(2, "b", "waiting");
        d.sit(3, "c", "locked");
        assert_eq!((d.turn(2), d.turn(1), d.turn(2)), (Turn::Nothing, open(""), Turn::Nothing));
        // Closed without an answer: the next one has its turn, and the first can be shown again.
        d.sit(1, "a", "closed");
        assert_eq!((d.turn(1), d.turn(2)), (Turn::Nothing, open("")));
        assert!(d.show(1, "t") && !d.show(3, "") && !d.show(9, ""));
        assert_eq!((d.turn(1), d.turn(2)), (Turn::Nothing, Turn::Yield));
        d.sit(2, "b", "waiting");
        assert_eq!((d.turn(2), d.turn(1)), (Turn::Nothing, open("t")));
        // 0 = the one that is open, once more.
        assert!(d.show(0, "again"));
        assert_eq!((d.turn(2), d.turn(1), d.turn(1)), (Turn::Nothing, open("again"), Turn::Nothing));
        assert!(d.leave(1) && !d.leave(1));
        assert_eq!((d.turn(3), d.turn(2)), (Turn::Nothing, open("")));
        assert_eq!(d.list().iter().map(|s| s.0).collect::<Vec<_>>(), [2, 3]);
    }
}
