//! agentos-agentd: the agent service (D62). It owns the model server, runs the loop and the
//! actions, applies the rules, and records everything. The window only talks to it over D-Bus.

mod actions;
mod agent;
mod approval;
mod changes;
mod clock;
mod config;
mod convert;
mod guard;
mod llama;
mod queue;
mod record;
mod shape;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod tests;

use std::os::unix::fs::DirBuilderExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo, interface};

use agent::{Agent, Event, ShowAgain};
use queue::Queue;
use record::Record;

const PATH: &str = "/org/agentos/Agent1";
/// The program name of our window. Its requests go first, because a person waits.
pub const WINDOW: &str = "agentos";
const MAX_REQUEST: usize = 8000;

enum Wake {
    Load,
    /// The queue has something new.
    Look,
}

struct Service {
    wake: Sender<Wake>,
    events: Sender<Event>,
    record: Arc<Mutex<Record>>,
    setup: i64,
    state: Arc<Mutex<(String, String)>>,
    queue: Arc<Mutex<Queue>>,
    cancel: Arc<AtomicBool>,
    now: Arc<Mutex<Now>>,
    show_again: Arc<ShowAgain>,
    /// Folders that may be read, and that may be changed.
    folders: (Vec<String>, Vec<String>),
}

/// For a window that opens during a request: its steps so far and the question to the user.
#[derive(Default)]
struct Now {
    steps: Vec<(i64, u32, String, String)>,
    question: Option<(i64, String, String)>,
}

fn oops(e: impl ToString) -> fdo::Error {
    fdo::Error::Failed(e.to_string())
}

/// Ends the service when the agent thread ends, also after a panic. Without it the service would take
/// requests that nobody runs. systemd starts it again.
struct EndTogether;
impl Drop for EndTogether {
    fn drop(&mut self) {
        eprintln!("agentos-agentd: the agent thread stopped");
        std::process::exit(1);
    }
}

/// Tells the programs where their requests stand.
fn tell(q: &Queue, events: &Sender<Event>) {
    for (id, before) in q.order() {
        let _ = events.send(Event::Queued(id, before));
    }
}

fn lock(q: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    q.lock().unwrap_or_else(|p| p.into_inner())
}

fn sender(h: &Header<'_>) -> fdo::Result<String> {
    h.sender().map(|s| s.to_string()).ok_or_else(|| oops("no sender"))
}

/// The name of the program behind a D-Bus name, for the record.
async fn program(conn: &Connection, client: &str) -> String {
    let pid = async { fdo::DBusProxy::new(conn).await.ok()?.get_connection_unix_process_id(client.try_into().ok()?).await.ok() }.await;
    pid.and_then(|p| std::fs::read_to_string(format!("/proc/{p}/comm")).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

#[interface(name = "org.agentos.Agent1")]
impl Service {
    /// Puts a request in the queue and returns its number. Where it stands, its steps and the
    /// answer come as signals. After a question, the next request of the same program answers it.
    async fn ask(&self, text: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_REQUEST {
            return Err(fdo::Error::InvalidArgs(format!("a request has 1 to {MAX_REQUEST} characters")));
        }
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        let mut q = lock(&self.queue);
        q.seen(&client, &program);
        let front = program == WINDOW;
        if q.full(&client, front) {
            return Err(fdo::Error::LimitsExceeded("Too many requests already wait. Try again later.".into()));
        }
        let question = q.question(&client);
        let id = self.record.lock().map_err(oops)?.request(self.setup, text, question, &program).map_err(oops)?;
        q.push(id, &client, text, question, front);
        // Try the model again, if it failed before.
        q.go_on();
        tell(&q, &self.events);
        self.wake.send(Wake::Look).map_err(oops)?;
        Ok(id)
    }

    /// Stops a request or takes it out of the queue; 0 stops whatever runs (a window that opened
    /// later does not know the number).
    fn cancel(&self, request: i64) -> fdo::Result<bool> {
        let mut q = lock(&self.queue);
        let running = q.running();
        if running.is_some() && (request == 0 || running == Some(request)) {
            self.cancel.store(true, Ordering::Relaxed);
            return Ok(true);
        }
        let out = q.remove(request);
        if out {
            self.record.lock().map_err(oops)?.end(request, "cancelled", "", None).map_err(oops)?;
            let _ = self.events.send(Event::Finished(request, "cancelled".into(), String::new()));
            tell(&q, &self.events);
        }
        Ok(out)
    }

    /// All requests in order, each with how many are before it; 0 = it runs now.
    fn queue(&self) -> Vec<(i64, u32)> {
        lock(&self.queue).order()
    }

    /// Requests of the window that were not done when the service stopped: number and text. They are
    /// handed out once and never run by themselves, because they may have changed something already.
    fn lost(&self) -> fdo::Result<record::Lost> {
        Ok(self.record.lock().map_err(oops)?.lost())
    }

    /// Loads the model ahead of a request (the window calls it when it opens).
    fn load(&self) -> fdo::Result<()> {
        self.wake.send(Wake::Load).map_err(oops)
    }

    /// The next request of this program does not answer its open question.
    fn new_topic(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        lock(&self.queue).forget_question(&sender(&header)?);
        Ok(())
    }

    /// State and text, as in the `StateChanged` signal.
    fn status(&self) -> fdo::Result<(String, String)> {
        Ok(self.state.lock().map_err(oops)?.clone())
    }

    /// The unfinished requests of this program, also those of an earlier window: number, text, how
    /// many are before it. They belong to the caller from now on.
    async fn unfinished(&self, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<Vec<(i64, String, u32)>> {
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        Ok(lock(&self.queue).adopt(&client, &program))
    }

    /// The steps so far of the request that runs, as in the `Step` signal.
    fn steps(&self) -> fdo::Result<Vec<(i64, u32, String, String)>> {
        Ok(self.now.lock().map_err(oops)?.steps.clone())
    }

    /// The question that waits for the user, as in the `Approval` signal; request 0 = none. There
    /// is no way to answer it here: only the question window can (D70).
    fn question(&self) -> fdo::Result<(i64, String, String)> {
        Ok(self.now.lock().map_err(oops)?.question.clone().unwrap_or_default())
    }

    /// Opens the window of the waiting question again. `token` is for the focus and may be empty.
    fn show_question(&self, token: &str) -> fdo::Result<bool> {
        let open = self.now.lock().map_err(oops)?.question.is_some();
        if open && token.len() < 500 {
            *self.show_again.0.lock().map_err(oops)? = Some(token.to_string());
        }
        Ok(open)
    }

    /// The folders that may be read, and the ones where files may be changed.
    fn folders(&self) -> (Vec<String>, Vec<String>) {
        self.folders.clone()
    }

    /// The newest changes first: number, time, action, what, state (`done`, `undone`, `denied`,
    /// `stopped`, `failed`, `asked`, `running`, `not answered`, `unknown`), result, can be undone, request.
    fn history(&self, limit: u32) -> fdo::Result<Vec<(i64, i64, String, String, String, String, bool, String)>> {
        let rows = self.record.lock().map_err(oops)?.changes(limit.min(500)).map_err(oops)?;
        Ok(rows.into_iter().map(|c| (c.id, c.t, c.action, c.target, if c.undone { "undone".into() } else { c.state }, c.result, c.can_undo, c.request)).collect())
    }

    /// Asks the user whether to undo a change of the history. Returns the number of the request.
    async fn undo(&self, change: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        let mut q = lock(&self.queue);
        q.seen(&client, &program);
        let front = program == WINDOW;
        if q.full(&client, front) {
            return Err(fdo::Error::LimitsExceeded("Too many requests already wait. Try again later.".into()));
        }
        let rec = self.record.lock().map_err(oops)?;
        let row = rec.changes(u32::MAX).map_err(oops)?.into_iter().find(|c| c.id == change && c.can_undo).ok_or_else(|| oops("This change cannot be undone."))?;
        let text = format!("Undo: {}", row.result);
        let id = rec.request(self.setup, &text, None, &program).map_err(oops)?;
        rec.undo_request(id, change).map_err(oops)?;
        q.push_undo(id, &client, &text, change, front);
        tell(&q, &self.events);
        self.wake.send(Wake::Look).map_err(oops)?;
        Ok(id)
    }

    /// `rating` is `good`, `wrong` or empty (takes the mark back); `note` says what it should have done.
    fn rate(&self, request: i64, rating: &str, note: &str) -> fdo::Result<bool> {
        if !["good", "wrong", ""].contains(&rating) {
            return Err(fdo::Error::InvalidArgs("rating must be good, wrong or empty".into()));
        }
        self.record.lock().map_err(oops)?.rate(request, rating, note).map_err(oops)
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, state: &str, text: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn step(emitter: &SignalEmitter<'_>, request: i64, n: u32, kind: &str, text: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn finished(emitter: &SignalEmitter<'_>, request: i64, kind: &str, text: &str) -> zbus::Result<()>;
    /// The question to the user about a change: `open`, `closed` (no window shows it), `answered`.
    #[zbus(signal)]
    async fn approval(emitter: &SignalEmitter<'_>, request: i64, state: &str, text: &str) -> zbus::Result<()>;
    /// Sent when the queue changes: how many requests are before this one; 0 = it runs now.
    #[zbus(signal)]
    async fn queued(emitter: &SignalEmitter<'_>, request: i64, before: u32) -> zbus::Result<()>;
}

fn main() {
    if let Err(e) = run() {
        eprintln!("agentos-agentd: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    approval::lock_process();
    let cfg_path = std::env::args().nth(1).map(Into::into).unwrap_or_else(|| config::xdg("XDG_CONFIG_HOME", ".config").join("config.yaml"));
    let (cfg, cfg_text) = config::load(&cfg_path)?;
    let data = config::xdg("XDG_DATA_HOME", ".local/share");
    let record = Record::open(&data.join("history.db"))?;
    let setup = record.setup(&setup_text(&cfg, &cfg_text))?;
    let folders: Vec<_> = cfg.folders.iter().map(|f| config::tilde(f)).collect();
    let mut guard = guard::Guard::new(&config::home(), &folders, &cfg.secret_names);
    if guard.roots.is_empty() {
        return Err("none of the `folders` in the settings exists".into());
    }
    let changes: Vec<_> = cfg.change_folders.iter().map(|f| config::tilde(f)).collect();
    if let Err(e) = guard.allow_changes(&changes) {
        // Reading still works, so go on without changes.
        eprintln!("change_folders: {e}. Files cannot be changed.");
        record.event(None, "changes off", &e)?;
        guard.change_roots.clear();
    }
    let backups = data.join("old-versions");
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&backups).map_err(|e| format!("{}: {e}", backups.display()))?;
    let question_program = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("agentos-question");
    let mut acts = actions::Actions::new(guard, &cfg.skip_folders)?;
    match convert::Converters::new(cfg.converters.as_ref().map_or_else(|| data.join("converters"), |f| config::tilde(f))) {
        Ok(c) => acts.office = Some(c),
        Err(e) => {
            eprintln!("Converters: {e}. Office files and PDF cannot be read or exported.");
            record.event(None, "converters off", &e)?;
        }
    }
    let list = |v: &[std::path::PathBuf]| v.iter().map(|p| acts.shown(p, true)).collect::<Vec<_>>();
    let shown_folders = (list(&acts.guard.roots), list(&acts.guard.change_roots));
    let record = Arc::new(Mutex::new(record));
    let (wake, inbox) = channel::<Wake>();
    let (out, events) = channel::<Event>();
    let state = Arc::new(Mutex::new(("off".to_string(), String::new())));
    let queue = Arc::new(Mutex::new(Queue::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    let now = Arc::new(Mutex::new(Now::default()));
    let show_again = Arc::new(ShowAgain::default());

    let steps = out.clone();
    let agent = Agent::new(cfg, acts, record.clone(), question_program, backups, show_again.clone(), Box::new(move |e| {
        let _ = steps.send(e);
    }))?;
    let service = Service { wake, events: out.clone(), record, setup, state: state.clone(), queue: queue.clone(), cancel: cancel.clone(), now: now.clone(), show_again, folders: shown_folders };
    let conn = zbus::block_on(async { zbus::connection::Builder::session().allow_name_replacements(false).replace_existing_names(false).name("org.agentos.Agent1").serve_at(PATH, service).build().await }).map_err(|e| format!("D-Bus: {e}"))?;

    std::thread::spawn(move || {
        // Dropped after the agent, which stops the model server first.
        let _end = EndTogether;
        let mut agent = agent;
        loop {
            let job = {
                let mut q = lock(&queue);
                let job = q.next(&cancel);
                if job.is_some() {
                    tell(&q, &out);
                }
                job.map(|j| (q.program(&j.client).to_string(), j))
            };
            if let Some((program, job)) = job {
                // Free for the next request before the window hears that this one ended.
                agent.handle(&job, &program, &cancel, |asked, no_model| {
                    let mut q = lock(&queue);
                    q.done(asked);
                    // Else every waiting request would fail for the same reason.
                    if no_model {
                        q.pause();
                    }
                });
                agent.give_way();
                continue;
            }
            match inbox.recv_timeout(Duration::from_millis(300)) {
                Ok(Wake::Load) => {
                    lock(&queue).go_on();
                    agent.preload();
                }
                Ok(Wake::Look) => {}
                Err(RecvTimeoutError::Timeout) => agent.tick(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });

    // Signals go out in order from this thread.
    let emitter = SignalEmitter::new(&conn, PATH).map_err(|e| e.to_string())?;
    for e in events {
        if let Ok(mut n) = now.lock() {
            n.note(&e);
        }
        let sent = zbus::block_on(async {
            match &e {
                Event::State(s, t) => {
                    if let Ok(mut st) = state.lock() {
                        *st = (s.to_string(), t.clone());
                    }
                    Service::state_changed(&emitter, s, t).await
                }
                Event::Step(id, n, k, t) => Service::step(&emitter, *id, *n, k, t).await,
                Event::Approval(id, s, t) => Service::approval(&emitter, *id, s, t).await,
                Event::Queued(id, n) => Service::queued(&emitter, *id, *n).await,
                Event::Finished(id, k, t) => Service::finished(&emitter, *id, k, t).await,
            }
        });
        if let Err(e) = sent {
            eprintln!("signal: {e}");
        }
    }
    Err("the agent thread stopped".into())
}

impl Now {
    fn note(&mut self, e: &Event) {
        match e {
            Event::Step(id, n, k, t) => {
                self.steps.retain(|s| s.0 == *id && !(*k == "thinking" && s.1 == *n && s.2 == *k));
                self.steps.push((*id, *n, k.to_string(), t.clone()));
            }
            Event::Approval(_, "answered", _) => self.question = None,
            Event::Approval(id, s, t) => self.question = Some((*id, s.to_string(), t.clone())),
            Event::Finished(id, ..) => self.steps.retain(|s| s.0 != *id),
            _ => {}
        }
    }
}

/// What produced the answers: program version, model and adapter files, and the settings.
fn setup_text(c: &config::Config, text: &str) -> String {
    let file = |p: &str| {
        let m = std::fs::metadata(config::tilde(p)).ok();
        let time = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        format!("{p} ({} bytes, modified {time})", m.map_or(0, |m| m.len()))
    };
    format!(
        "agentd: {}\nserver: {}\nmodel: {}\nadapter: {}\n--- settings ---\n{text}",
        env!("CARGO_PKG_VERSION"),
        file(&c.server),
        file(&c.model),
        c.adapter.as_deref().map(file).unwrap_or_else(|| "none".into())
    )
}
