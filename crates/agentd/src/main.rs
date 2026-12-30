//! agentos-agentd: the agent service (D62). It owns the model server, runs the loop and the
//! actions, applies the rules, and records everything. The window only talks to it over D-Bus.

mod actions;
mod agent;
mod approval;
mod aside;
mod browser;
mod calendar;
#[cfg(test)]
mod browser_tests;
mod changes;
mod claude;
mod claude_logs;
mod clock;
mod config;
mod convert;
mod dates;
mod docs;
mod editor;
mod edits;
mod formula;
mod forms;
mod goes_on;
mod guard;
mod html;
mod llama;
mod locks;
mod look;
mod signer;
mod mail;
mod queue;
mod record;
mod rewrite;
mod runs;
mod search;
mod shape;
mod sites;
mod sheets;
mod thread;
mod tool;
mod vault;
mod workflows;
mod xml;
#[cfg(test)]
mod claude_logs_tests;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod folder_tests;
#[cfg(test)]
mod pim_tests;
#[cfg(test)]
mod tests;

use std::os::unix::fs::DirBuilderExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo, interface};

use agent::{Agent, Event};
use aside::{Hub, guard as lock};
use record::Record;
use workflows::By;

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
    hub: Arc<Hub>,
    setup: i64,
    state: Arc<Mutex<(String, String)>>,
    steps: Arc<Mutex<Steps>>,
    /// It knows the folders that may be read, and where files may be changed.
    folders: guard::Guard,
    /// Claude can be asked.
    claude: bool,
    teacher: Option<claude::Claude>,
    /// Stops Claude while it edits a workflow; nothing = it edits none.
    editing: Mutex<Option<Arc<AtomicBool>>>,
    /// How many proposals of Claude there were, and the last one while it waits for a yes.
    proposal: Mutex<(i64, Option<rewrite::Proposal>)>,
    /// What is switched on.
    areas: Vec<String>,
    /// The actions that a saved workflow may use now.
    vocab: agentos_core::vocab::Vocab,
    sites: Arc<sites::Store>,
}

/// What a request asks: request, who asks (see `Card`), each question with its choices.
type Asking = (i64, String, Vec<(String, Vec<String>)>);

/// A change: number, time, action, what, state, result, can be undone, request.
type Row = (i64, i64, String, String, String, String, bool, String);

/// A finished request: number, time, text, how it ended, Claude did it.
type Past = (i64, i64, String, String, bool);

/// The rest of it: answer or error, seconds, mark, note, steps, changes, the saved workflow, and whether
/// Claude could do it (it needed only the web).
type Rest = (String, f64, String, String, Vec<(u32, String, String)>, Vec<Row>, String, bool);

fn row(c: record::Change) -> Row {
    (c.id, c.t, c.action, c.target, if c.undone { "undone".into() } else { c.state }, c.result, c.can_undo, c.request)
}

/// The steps so far of the requests that are not over, for a window that opens meanwhile.
type Steps = Vec<(i64, u32, String, String)>;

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

fn sender(h: &Header<'_>) -> fdo::Result<String> {
    h.sender().map(|s| s.to_string()).ok_or_else(|| oops("no sender"))
}

/// The name of the program behind a D-Bus name, for the record.
async fn program(conn: &Connection, client: &str) -> String {
    let pid = async { fdo::DBusProxy::new(conn).await.ok()?.get_connection_unix_process_id(client.try_into().ok()?).await.ok() }.await;
    pid.and_then(|p| std::fs::read_to_string(format!("/proc/{p}/comm")).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// Waits in a thread of its own, as for the keyring: a method of the D-Bus service may not block.
async fn apart<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> fdo::Result<T> {
    use std::task::{Poll, Waker};
    type Place<T> = std::sync::Mutex<(Option<std::thread::Result<T>>, Option<Waker>)>;
    let place: Arc<Place<T>> = Arc::new(std::sync::Mutex::new((None, None)));
    let there = place.clone();
    std::thread::spawn(move || {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        let mut p = lock(&there);
        p.0 = Some(done);
        if let Some(w) = p.1.take() {
            w.wake();
        }
    });
    std::future::poll_fn(move |c| {
        let mut p = lock(&place);
        match p.0.take() {
            Some(r) => Poll::Ready(r.map_err(|_| oops("It broke off."))),
            None => {
                p.1 = Some(c.waker().clone());
                Poll::Pending
            }
        }
    })
    .await
}

fn only_ours() -> fdo::Error {
    fdo::Error::AccessDenied("Only the window of AgentOS can do this.".into())
}

/// The owner's texts and the start of a workflow come from the window, as an answer does.
async fn only_window(header: &Header<'_>, conn: &Connection) -> fdo::Result<()> {
    if program(conn, &sender(header)?).await == WINDOW { Ok(()) } else { Err(only_ours()) }
}

/// One edit by Claude. What goes there and what comes back stands in the record.
fn edit_it(hub: &Hub, sites: &sites::Store, c: &claude::Claude, name: &str, base: i64, request: &str, said: &[(String, String)], stop: &AtomicBool) -> Result<(rewrite::Reply, Option<workflows::Workflow>), String> {
    hub.vault.refresh();
    let w = hub.workflows.get(name).ok_or("This workflow is not there any more, or its file cannot be read.")?;
    hub.workflows.seen(&w)?;
    if hub.workflows.newest(name)? != base {
        return Err("It was changed meanwhile, by a run or in the file. Open it again.".into());
    }
    let (site, vocab) = (w.form.as_ref().and_then(|f| sites.read(&f.site)), agent::vocab()?);
    let system = rewrite::system(&vocab, &claude::MAY, w.form.is_some())?;
    let ask = |prompt: &str| {
        // No secret value of the vault goes there, and none comes into a workflow.
        let prompt = hub.vault.hide(prompt);
        lock(&hub.record).event(None, "claude edits", &format!("{name}\n{prompt}"))?;
        let r = c.ask(&system, &prompt, agent::CLAUDE_STEP, stop).map(|t| hub.vault.hide(&t.content)).map_err(|e| match e {
            tool::Broken::Cancelled => "Stopped.".to_string(),
            tool::Broken::Late => "Claude took too long.".into(),
            tool::Broken::TooMuch => "Claude wrote too much.".into(),
            tool::Broken::Failed(e) => e,
        });
        lock(&hub.record).event(None, "claude edited", &format!("{name}\n{}", r.as_ref().unwrap_or_else(|e| e)))?;
        r
    };
    rewrite::rewrite(&w, site.as_ref(), request, said, &vocab, &claude::MAY, ask)
}

impl Service {
    /// A new request takes its place in the queue. `more` writes what else the record needs of it, before it can start.
    fn queue_up(&self, client: &str, program: &str, text: &str, claude: bool, more: impl FnOnce(&Record, i64) -> Result<(), String>) -> fdo::Result<i64> {
        if claude && !self.claude {
            return Err(fdo::Error::NotSupported("Claude is not set up in the settings.".into()));
        }
        let mut q = lock(&self.hub.queue);
        q.seen(client, program);
        let front = program == WINDOW;
        if q.full(client, front) {
            return Err(fdo::Error::LimitsExceeded("Too many requests already wait. Try again later.".into()));
        }
        let rec = lock(&self.hub.record);
        let id = rec.request(self.setup, text, program).map_err(oops)?;
        more(&rec, id).map_err(oops)?;
        drop(rec);
        if claude {
            q.push_claude(id, client, text, front);
        } else {
            q.push(id, client, text, front);
            // Try the model again, if it failed before.
            q.go_on();
        }
        self.hub.tell(&q);
        self.wake.send(Wake::Look).map_err(oops)?;
        Ok(id)
    }

    /// A new request that goes on where this one broke off, with what the user says about it.
    fn continue_it(&self, request: i64, told: &str, client: String, program: String) -> fdo::Result<i64> {
        let mut q = lock(&self.hub.queue);
        q.seen(&client, &program);
        let front = program == WINDOW;
        if q.full(&client, front) {
            return Err(fdo::Error::LimitsExceeded("Too many requests already wait. Try again later.".into()));
        }
        let rec = lock(&self.hub.record);
        let b = rec.stopped(request).map_err(oops)?.ok_or_else(|| oops("This request cannot go on. Send it again."))?;
        if b.claude && !self.claude {
            return Err(fdo::Error::NotSupported("Claude is not set up in the settings.".into()));
        }
        let id = rec.request(self.setup, &b.text, &program).map_err(oops)?;
        rec.goes_on(id, request).map_err(oops)?;
        if !told.is_empty() {
            let page = rec.last_page(request).map_err(oops)?;
            rec.fixed(id, "told", told, &page).map_err(oops)?;
            let _ = self.hub.events.send(Event::Step(id, 0, "told", told.into()));
        }
        drop(rec);
        if b.claude { q.push_claude(id, &client, &b.text, front) } else { q.push(id, &client, &b.text, front) }
        q.go_on();
        self.hub.tell(&q);
        self.wake.send(Wake::Look).map_err(oops)?;
        Ok(id)
    }

    /// The user's words to a request that is stuck: as long as an instruction, so that they can become one.
    async fn told(&self, text: &str) -> fdo::Result<String> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > workflows::MAX_TEXT {
            return Err(fdo::Error::InvalidArgs(format!("the text has 1 to {} characters", workflows::MAX_TEXT)));
        }
        self.without_secrets(text).await
    }

    /// A secret value that the user typed into a request, as far as the vault knows it (D104).
    async fn without_secrets(&self, text: &str) -> fdo::Result<String> {
        let (v, text) = (self.hub.vault.clone(), text.to_string());
        apart(move || {
            v.refresh();
            v.hide(&text)
        })
        .await
    }
}

/// The file with values that the user has already, and what of it is not saved yet.
fn own_file(folders: &guard::Guard, v: &vault::Vault) -> Option<(std::path::PathBuf, Vec<(String, bool, String)>)> {
    const NAME: &str = "Job_Application_Profile.md";
    let ok = |p: &std::path::Path| folders.check(p).ok().filter(|p| p.is_file());
    let below = |d: &std::path::Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect::<Vec<_>>();
    let mut dirs = folders.roots();
    for _ in 0..3 {
        if let Some(p) = dirs.iter().find_map(|d| ok(&d.join(NAME))) {
            let text = std::fs::read_to_string(&p).ok()?;
            return Some((p, vault::of_file(&text).into_iter().filter(|x| v.get(&x.0).is_none()).collect()));
        }
        dirs = dirs.iter().flat_map(|d| below(d)).take(2000).collect();
    }
    None
}

/// Key, secret or not, the value (empty for a secret one), and the sites that may get it.
type Datum = (String, bool, String, Vec<String>);

#[interface(name = "org.agentos.Agent1")]
impl Service {
    /// Puts a request in the queue and returns its number. Where it stands, its steps and the
    /// answer come as signals. It never answers a question: `Answer` does.
    async fn ask(&self, text: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_REQUEST {
            return Err(fdo::Error::InvalidArgs(format!("a request has 1 to {MAX_REQUEST} characters")));
        }
        let text = &self.without_secrets(text).await?;
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        self.queue_up(&client, &program, text, false, |_, _| Ok(()))
    }

    /// Like `Ask`, but Claude does it with the web actions of this service, and then writes a workflow
    /// for the local model (D85). The request and the pages it reads go to Anthropic.
    async fn ask_claude(&self, text: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        if !self.claude {
            return Err(fdo::Error::NotSupported("Claude is not set up in the settings.".into()));
        }
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_REQUEST {
            return Err(fdo::Error::InvalidArgs(format!("a request has 1 to {MAX_REQUEST} characters")));
        }
        let text = &self.without_secrets(text).await?;
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        self.queue_up(&client, &program, text, true, |_, _| Ok(()))
    }

    /// Like `Ask` and `AskClaude`, from the window (D113): `after` = the request that these words go on from,
    /// or 0 for a new one; `reference` = a saved workflow that helps, or empty. With Claude the click is the yes to
    /// send the words of the user and Claude's earlier answers.
    async fn send(&self, after: i64, text: &str, claude: bool, reference: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        only_window(&header, conn).await?;
        let text = text.trim();
        if text.is_empty() || text.len() > MAX_REQUEST {
            return Err(fdo::Error::InvalidArgs(format!("a request has 1 to {MAX_REQUEST} characters")));
        }
        let text = &self.without_secrets(text).await?;
        if !reference.is_empty() && !self.hub.workflows.all(&self.vocab, &claude::MAY).iter().any(|w| w.name == reference) {
            return Err(oops("This workflow is not there any more, or it is not right."));
        }
        if after != 0 && !lock(&self.hub.record).may_follow(after).map_err(oops)? {
            return Err(oops("Go on from the newest answer of this request, or wait until it is over."));
        }
        self.queue_up(&sender(&header)?, WINDOW, text, claude, |rec, id| {
            if after != 0 {
                rec.follows(id, after)?;
            }
            if reference.is_empty() { Ok(()) } else { rec.refer(id, reference) }
        })
    }

    /// The requests of the thread of this one up to it, the first one first: number, words, and whether the user
    /// typed them there (else it is a "Continue"). Then the workflow that helps it, or nothing.
    async fn thread(&self, request: i64) -> fdo::Result<(Vec<(i64, String, bool)>, String)> {
        let rec = lock(&self.hub.record);
        let mut l = Vec::new();
        for id in rec.chain(request).map_err(oops)? {
            let words = rec.text_of(id).map_err(oops)?.map_or(String::new(), |x| x.0);
            l.push((id, words, rec.is_follow(id).map_err(oops)?));
        }
        Ok((l, rec.reference(request).map_err(oops)?.unwrap_or_default()))
    }

    /// Takes the whole thread of a request out of the history, with its steps, answers and the old versions
    /// that "Undo" needs. Returns the numbers of its requests.
    async fn delete(&self, request: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<Vec<i64>> {
        only_window(&header, conn).await?;
        let (ids, changes) = lock(&self.hub.record).delete_thread(request).map_err(oops)?.ok_or_else(|| oops("Stop it first. A request that runs or waits cannot be deleted."))?;
        for c in changes {
            let _ = std::fs::remove_file(self.hub.backups.join(c.to_string()));
        }
        lock(&self.hub.offers).retain(|o| !ids.contains(&o.0));
        Ok(ids)
    }

    /// Saves the way that Claude went beyond a workflow, when the user says so: `version` = as a new version of
    /// that workflow, else as a new one.
    async fn save_way(&self, request: i64, version: bool, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<()> {
        only_window(&header, conn).await?;
        let mut l = lock(&self.hub.offers);
        let i = l.iter().position(|o| o.0 == request).ok_or_else(|| oops("This cannot be saved any more. The service was started again since."))?;
        let (_, write) = l.remove(i);
        drop(l);
        write(version);
        Ok(())
    }

    /// What a request had done before it broke off, in words for the user; empty = it cannot go on (D103).
    fn stopped(&self, request: i64) -> fdo::Result<String> {
        Ok(lock(&self.hub.record).stopped(request).map_err(oops)?.map_or(String::new(), |b| b.words()))
    }

    /// A new request that goes on where this one broke off, with the same model. Returns its number.
    async fn go_on(&self, request: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        self.continue_it(request, "", client, program)
    }

    /// The same, with words of the user for the model about what to do (D112). They are no yes to anything.
    async fn go_on_with(&self, request: i64, text: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        only_window(&header, conn).await?;
        let text = self.told(text).await?;
        self.continue_it(request, &text, sender(&header)?, WINDOW.into())
    }

    /// Lets a request wait for the user before its next step. What it does now is still done. False when it has
    /// not started, or waits already.
    async fn pause(&self, request: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<bool> {
        only_window(&header, conn).await?;
        let sign = lock(&self.hub.queue).pauser(request);
        Ok(sign.map(|s| s.store(true, Ordering::Relaxed)).is_some())
    }

    /// How a request goes on that is stuck or paused: `told` with the words of the user, `myself` = the user did the
    /// part by hand, `claude` = Claude does it. With the last one the request, the workflow and the user's
    /// instructions go to Anthropic.
    async fn fix(&self, request: i64, how: &str, text: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<()> {
        only_window(&header, conn).await?;
        let text = match how {
            "told" => self.told(text).await?,
            "myself" => String::new(),
            "claude" if self.claude => String::new(),
            "claude" => return Err(fdo::Error::NotSupported("Claude is not set up in the settings.".into())),
            _ => return Err(fdo::Error::InvalidArgs("how must be told, myself or claude".into())),
        };
        if self.hub.fix(request, how, &text).map_err(oops)? { Ok(()) } else { Err(oops("This request does not wait any more.")) }
    }

    /// After a run that went on well: what the user said to it (`n`, see `runs::Correction`) becomes an instruction
    /// of its workflow, for the page with this mark or for the whole one. `keep` false = the user does not want
    /// that, and is not asked again. Returns the newest version and what is wrong; then nothing was saved.
    #[allow(clippy::too_many_arguments)]
    async fn remember(&self, request: i64, n: i64, keep: bool, base: i64, page: String, instead: u32, text: String, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<(i64, Vec<workflows::Fault>)> {
        only_window(&header, conn).await?;
        let hub = self.hub.clone();
        apart(move || {
            let run = lock(&hub.record).whole_run(request).map_err(oops)?.ok_or_else(|| oops("There is no such request."))?;
            if !run.corrections.iter().any(|c| c.kind == "told" && c.n == n) {
                return Err(oops("There is nothing to remember."));
            }
            let mut out = (0, vec![]);
            if keep {
                if run.kind != "reply" || run.stuck.is_some() || run.workflow.is_empty() {
                    return Err(oops("Only what helped a run with a saved workflow to its end can be remembered."));
                }
                hub.vault.refresh();
                let vocab = agent::vocab().map_err(oops)?;
                let by = By::owner("Remembered from a run that was stuck");
                out = hub.workflows.edit(&run.workflow, base, by, |w| editor::remember(w, &page, instead as usize, &text, &hub.vault, &vocab, &claude::MAY)).map_err(oops)?;
            }
            if out.1.is_empty() {
                lock(&hub.record).remembered(request, n).map_err(oops)?;
            }
            Ok(out)
        })
        .await?
    }

    /// Answers what a request asks with the signal `Asks`, one answer for each question: the text, and
    /// whether to use it always. An empty text = "You decide", or "It is in my request" for a saved
    /// question. The answer goes to the model that asked, as text. It is never a yes to a change: only the question window can give
    /// that (D70). Taken only from the program that made the request.
    async fn answer(&self, request: i64, answers: Vec<(String, bool)>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<()> {
        let answers: Vec<_> = answers.into_iter().map(|(t, keep)| (t.trim().to_string(), keep)).collect();
        if answers.iter().any(|a| a.0.len() > MAX_REQUEST) {
            return Err(fdo::Error::InvalidArgs(format!("an answer has at most {MAX_REQUEST} characters")));
        }
        let over = || oops("This question is no longer open.");
        let client = sender(&header)?;
        let owner = lock(&self.hub.queue).aside_of(request);
        let (owner, its_program) = owner.ok_or_else(over)?;
        // A program that was started again has a new name on D-Bus; the old one is then gone.
        if owner != client {
            let there = fdo::DBusProxy::new(conn).await.map_err(oops)?.name_has_owner(owner.as_str().try_into().map_err(oops)?).await?;
            if there || its_program.is_empty() || its_program != program(conn, &client).await {
                return Err(fdo::Error::AccessDenied("Only the program that made the request can answer.".into()));
            }
        }
        if self.hub.answer(request, answers).map_err(oops)? { Ok(()) } else { Err(over()) }
    }

    /// The saved values of the user (D104), and what is wrong with the keyring, or nothing. A secret value
    /// is not in it: the window reads that from the keyring itself, when the user wants to see it.
    async fn my_data(&self) -> fdo::Result<(String, Vec<Datum>)> {
        let v = self.hub.vault.clone();
        apart(move || {
            v.refresh();
            let l = v.all().into_iter().map(|e| {
                let sites = v.sites_of(&e.key);
                (e.key, e.secret, if e.secret { String::new() } else { e.value }, sites)
            });
            (v.trouble().map_or(String::new(), |t| t.text().into()), l.collect())
        })
        .await
    }

    /// Saves a normal value. A secret one never comes this way.
    async fn set_data(&self, key: String, value: String) -> fdo::Result<()> {
        let v = self.hub.vault.clone();
        apart(move || {
            if v.get(&key).is_some_and(|e| e.secret) {
                return Err(oops("This key has a secret value. Remove it first."));
            }
            v.set(&key, false, &value).map_err(oops)
        })
        .await?
    }

    /// The window has written a secret value into the keyring. False = it is not there.
    async fn data_written(&self, key: String) -> fdo::Result<bool> {
        let v = self.hub.vault.clone();
        apart(move || v.written(&key)).await
    }

    async fn forget_data(&self, key: String) -> fdo::Result<bool> {
        let v = self.hub.vault.clone();
        apart(move || v.remove(&key).map_err(oops)).await?
    }

    /// Asks again for each site before this secret value goes there.
    fn ask_again_for(&self, key: &str) -> fdo::Result<()> {
        self.hub.vault.ask_again(key).map_err(oops)
    }

    /// A file of the user with such values: its path, and the keys that are not saved yet, each with
    /// whether it is secret. No values.
    async fn data_offer(&self) -> fdo::Result<(String, Vec<(String, bool)>)> {
        let (v, folders) = (self.hub.vault.clone(), self.folders.clone());
        apart(move || {
            v.refresh();
            own_file(&folders, &v).map_or_else(Default::default, |(p, l)| (p.to_string_lossy().into_owned(), l.into_iter().map(|x| (x.0, x.1)).collect()))
        })
        .await
    }

    /// After the user's yes in the window: saves these keys of that file. The file stays.
    async fn take_data(&self, keys: Vec<String>) -> fdo::Result<u32> {
        let (v, folders) = (self.hub.vault.clone(), self.folders.clone());
        apart(move || {
            let Some((_, l)) = own_file(&folders, &v) else { return Ok(0) };
            let mut n = 0;
            for (k, secret, value) in l.into_iter().filter(|x| keys.contains(&x.0)) {
                v.set(&k, secret, &value).map_err(|e| oops(format!("{k}: {e} {n} values were saved.")))?;
                n += 1;
            }
            Ok(n)
        })
        .await?
    }

    /// What requests ask the user now, as in the signal `Asks`.
    fn asking(&self) -> Vec<Asking> {
        self.hub.asks.list().into_iter().map(|(id, c)| (id, c.kind, c.questions)).collect()
    }

    /// Can Claude be asked?
    fn claude(&self) -> bool {
        self.claude
    }

    /// The saved workflows as JSON (see `editor::Card`), also those whose file is not right.
    async fn workflows(&self) -> fdo::Result<String> {
        let hub = self.hub.clone();
        apart(move || {
            let list = hub.workflows.list(&agent::vocab().map_err(oops)?, &claude::MAY);
            // The record is free between two cards, so that a run that works does not wait for all of them.
            let cards = list.into_iter().map(|w| editor::card(&lock(&hub.record), w)).collect::<Result<Vec<_>, _>>().map_err(oops)?;
            serde_json::to_string(&cards).map_err(oops)
        })
        .await?
    }

    /// One workflow with all that the editor shows, as JSON (see `editor::Shown`).
    async fn workflow(&self, name: String) -> fdo::Result<String> {
        let (hub, sites) = (self.hub.clone(), self.sites.clone());
        apart(move || {
            // For what My data answers.
            hub.vault.refresh();
            let w = hub.workflows.get(&name).ok_or_else(|| oops("This workflow is not there any more, or its file cannot be read."))?;
            hub.workflows.seen(&w).map_err(oops)?;
            let version = hub.workflows.newest(&name).map_err(oops)?;
            let site = w.form.as_ref().and_then(|f| sites.read(&f.site));
            serde_json::to_string(&editor::show(&w, version, site.as_ref(), &hub.vault, &agent::vocab().map_err(oops)?, &claude::MAY)).map_err(oops)
        })
        .await?
    }

    /// The owner changed a workflow in the window: `text` is `editor::Edited` as JSON, `base` the version that
    /// was changed. Returns the newest version, and what is wrong, each with its place; then nothing was saved.
    async fn save_workflow(&self, name: String, base: i64, text: String, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<(i64, Vec<workflows::Fault>)> {
        only_window(&header, conn).await?;
        let e: editor::Edited = serde_json::from_str(&text).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let hub = self.hub.clone();
        apart(move || {
            hub.vault.refresh();
            let vocab = agent::vocab().map_err(oops)?;
            hub.workflows.edit(&name, base, By::owner("Changed in the window"), |w| editor::apply(w, e, &hub.vault, &vocab, &claude::MAY)).map_err(oops)
        })
        .await?
    }

    /// Claude changes a workflow as `request` says (see `rewrite.rs`), one at a time. The click is the yes to send the
    /// saved text, the request and `said`: the questions of Claude about it until now, with the answers. Returns
    /// `rewrite::Reply` as JSON. Nothing is saved.
    #[allow(clippy::too_many_arguments)]
    async fn edit_with_claude(&self, name: String, base: i64, request: String, said: Vec<(String, String)>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<String> {
        only_window(&header, conn).await?;
        let c = self.teacher.clone().ok_or_else(|| fdo::Error::NotSupported("Claude is not set up in the settings.".into()))?;
        let request = workflows::one_line(&request);
        let said: Vec<_> = said.iter().map(|(q, a)| (workflows::one_line(q), workflows::one_line(a))).collect();
        let wrong = |t: &str, max: usize| t.is_empty() || t.chars().count() > max;
        if wrong(&request, workflows::MAX_REQUEST) || said.iter().flat_map(|(q, a)| [q, a]).any(|t| wrong(t, workflows::MAX_TEXT)) {
            return Err(fdo::Error::InvalidArgs(format!("a request has 1 to {} characters, a question and an answer 1 to {}", workflows::MAX_REQUEST, workflows::MAX_TEXT)));
        }
        if said.len() > rewrite::MAX_QUESTIONS {
            return Err(fdo::Error::InvalidArgs(format!("Claude asks at most {} questions", rewrite::MAX_QUESTIONS)));
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut e = lock(&self.editing);
            if e.is_some() {
                return Err(oops("Claude still works on another edit. Try it again in a moment."));
            }
            *e = Some(stop.clone());
        }
        let (hub, sites) = (self.hub.clone(), self.sites.clone());
        lock(&self.proposal).1 = None;
        let (of, words) = (name.clone(), request.clone());
        let r = apart(move || edit_it(&hub, &sites, &c, &name, base, &request, &said, &stop)).await;
        *lock(&self.editing) = None;
        let (mut reply, new) = r?.map_err(oops)?;
        if let Some(new) = new {
            let mut p = lock(&self.proposal);
            p.0 += 1;
            reply.proposal = p.0;
            p.1 = Some(rewrite::Proposal { n: p.0, name: of, base, request: words, new });
        }
        serde_json::to_string(&reply).map_err(oops)
    }

    /// The owner says yes to exactly this proposal of `EditWithClaude`. Returns the number of the new version.
    async fn accept_edit(&self, name: String, proposal: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        only_window(&header, conn).await?;
        let p = lock(&self.proposal).1.take_if(|p| p.n == proposal && p.name == name).ok_or_else(|| oops("This proposal is not there any more. Ask Claude again."))?;
        let hub = self.hub.clone();
        apart(move || {
            // A value may have become secret since then.
            hub.vault.refresh();
            rewrite::save(p, &hub.workflows, &hub.vault, &agent::vocab().map_err(oops)?, &claude::MAY).map_err(oops)
        })
        .await?
    }

    /// Stops Claude while it edits a workflow. False = it edits none.
    async fn stop_edit(&self, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<bool> {
        only_window(&header, conn).await?;
        Ok(lock(&self.editing).as_ref().map(|s| s.store(true, Ordering::Relaxed)).is_some())
    }

    /// The last versions of a workflow with their differences, as JSON (see `editor::Version`).
    fn versions(&self, name: &str) -> fdo::Result<String> {
        let site = self.hub.workflows.get(name).and_then(|w| self.sites.read(&w.form?.site));
        let l = editor::versions(&lock(&self.hub.record), name, 50, site.as_ref()).map_err(oops)?;
        serde_json::to_string(&l).map_err(oops)
    }

    /// The text of version `n` again, as a new version. Returns the same as `SaveWorkflow`.
    async fn go_back(&self, name: String, base: i64, n: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<(i64, Vec<workflows::Fault>)> {
        only_window(&header, conn).await?;
        let hub = self.hub.clone();
        apart(move || {
            // A value may have become secret since that version.
            hub.vault.refresh();
            let text = lock(&hub.record).version_text(&name, n).map_err(oops)?.ok_or_else(|| oops("There is no such version."))?;
            let then = workflows::parsed(&text).map_err(oops)?;
            let vocab = agent::vocab().map_err(oops)?;
            hub.workflows.edit(&name, base, By::owner(&format!("Back to version {n}")), |w| editor::back(w, then, &hub.vault, &vocab, &claude::MAY)).map_err(oops)
        })
        .await?
    }

    /// Starts exactly this workflow (D109): its inputs and answers by their names. An answer that is left out
    /// comes from the workflow or from My data. Returns the number of the request and its text.
    async fn run_workflow(&self, name: &str, claude: bool, inputs: Vec<(String, String)>, answers: Vec<(String, String)>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<(i64, String)> {
        only_window(&header, conn).await?;
        let v = self.hub.vault.clone();
        apart(move || v.refresh()).await?;
        let w = self.hub.workflows.all(&self.vocab, &claude::MAY).into_iter().find(|w| w.name == name).ok_or_else(|| oops("This workflow is not there any more, or it is not right."))?;
        let c = editor::Chosen::new(&w, &inputs, &answers, &self.hub.vault).map_err(fdo::Error::InvalidArgs)?;
        let text = c.request(&w.title);
        let id = self.queue_up(&sender(&header)?, WINDOW, &text, claude, |rec, id| rec.choose(id, &c))?;
        Ok((id, text))
    }

    /// The same request once more from its start, by the local model or by Claude. One that was started with
    /// the button of a workflow uses that again.
    async fn again(&self, request: i64, claude: bool, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        let (text, chosen) = {
            let rec = lock(&self.hub.record);
            (rec.text_of(request).map_err(oops)?.ok_or_else(|| oops("There is no such request."))?.0, rec.chosen(request).map_err(oops)?)
        };
        if chosen.is_some() && program != WINDOW {
            return Err(only_ours());
        }
        self.queue_up(&client, &program, &text, claude, |rec, id| chosen.iter().try_for_each(|c| rec.choose(id, c)))
    }

    /// The local model no longer uses this workflow. The file goes to the folder `old`.
    async fn forget_workflow(&self, name: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<bool> {
        only_window(&header, conn).await?;
        self.hub.workflows.remove(name, clock::now()).map_err(oops)
    }

    /// What was learned about the pages of web sites: host and text.
    fn sites(&self) -> Vec<(String, String)> {
        self.sites.all()
    }

    /// Removes the notes of one site. False when there are none.
    fn forget_site(&self, host: &str) -> fdo::Result<bool> {
        self.sites.remove(host).map_err(oops)
    }

    /// `new`, `checked` or `paused`; the local model does not get a paused one. False when there is none.
    async fn set_workflow(&self, name: &str, state: &str, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<bool> {
        only_window(&header, conn).await?;
        let s = workflows::State::from_word(state).ok_or_else(|| fdo::Error::InvalidArgs("state must be new, checked or paused".into()))?;
        self.hub.workflows.update(name, By::owner("The state was changed"), |w| w.state = s).map_err(oops)
    }

    /// Stops a request or takes it out of the queue; 0 stops whatever runs, or else the one whose
    /// question is open.
    fn cancel(&self, request: i64) -> fdo::Result<bool> {
        let running = lock(&self.hub.queue).running();
        let request = match request {
            0 => running.or_else(|| self.hub.desk.list().first().map(|l| l.0)).or_else(|| self.hub.asks.list().first().map(|l| l.0)).unwrap_or(0),
            r => r,
        };
        if self.hub.stop_ask(request) {
            return Ok(true);
        }
        let mut q = lock(&self.hub.queue);
        if let Some(stop) = q.stopper(request) {
            stop.store(true, Ordering::Relaxed);
            return Ok(true);
        }
        let out = q.remove(request);
        if out {
            lock(&self.hub.record).end(request, "cancelled", "", None).map_err(oops)?;
            let _ = self.hub.events.send(Event::Finished(request, "cancelled".into(), String::new()));
            self.hub.tell(&q);
        }
        Ok(out)
    }

    /// All requests in order, each with how many are before it; 0 = it runs now. Those that wait for
    /// the user or for a file are not in it: see `Questions`.
    fn queue(&self) -> Vec<(i64, u32)> {
        lock(&self.hub.queue).order()
    }

    /// Requests of the window that were not done when the service stopped: number and text. They are
    /// handed out once and never run by themselves, because they may have changed something already.
    fn lost(&self) -> fdo::Result<record::Lost> {
        Ok(lock(&self.hub.record).lost())
    }

    /// Loads the model ahead of a request (the window calls it when it opens).
    fn load(&self) -> fdo::Result<()> {
        self.wake.send(Wake::Load).map_err(oops)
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
        Ok(lock(&self.hub.queue).adopt(&client, &program))
    }

    /// The steps so far of all requests that are not over, as in the `Step` signal.
    fn steps(&self) -> Steps {
        lock(&self.steps).clone()
    }

    /// The question that waits for the user, as in the `Approval` signal; request 0 = none. There
    /// is no way to answer it here: only the question window can (D70).
    fn question(&self) -> (i64, String, String) {
        self.hub.desk.list().into_iter().find(|q| q.1 != "locked").unwrap_or_default()
    }

    /// Everything that waits for the user or for a file: request, state, what is asked. The one
    /// that is open or was closed comes first.
    fn questions(&self) -> Vec<(i64, String, String)> {
        self.hub.desk.list()
    }

    /// Opens the window of the waiting question again. `token` is for the focus and may be empty.
    fn show_question(&self, token: &str) -> bool {
        self.show_question_of(0, token)
    }

    /// The same for the question of one request; another one that is open waits until after it.
    fn show_question_of(&self, request: i64, token: &str) -> bool {
        token.len() < 500 && self.hub.desk.show(request, token)
    }

    /// The folders that may be read, and the ones where files may be changed.
    fn folders(&self) -> (Vec<String>, Vec<String>) {
        let list = |v: Vec<std::path::PathBuf>| v.iter().map(|p| self.folders.shown(p, true)).collect();
        (list(self.folders.roots()), list(self.folders.change_roots()))
    }

    /// Takes a folder away, named as `folders` names it; it works at once. `change` = files in it may no
    /// longer be changed, but still be read. There is no call that adds one: only the user's yes in the
    /// question window does (D70).
    fn remove_folder(&self, folder: &str, change: bool) -> fdo::Result<bool> {
        let gone = self.folders.remove(&self.folders.expand(folder), change).map_err(oops)?;
        if gone {
            lock(&self.hub.record).event(None, if change { "folder removed: change" } else { "folder removed: read" }, folder).map_err(oops)?;
        }
        Ok(gone)
    }

    /// The newest changes first: number, time, action, what, state (`done`, `undone`, `denied`,
    /// `stopped`, `failed`, `asked`, `running`, `not answered`, `unknown`), result, can be undone, request.
    fn history(&self, limit: u32) -> fdo::Result<Vec<Row>> {
        let rows = lock(&self.hub.record).changes(limit.min(500), None).map_err(oops)?;
        Ok(rows.into_iter().map(row).collect())
    }

    /// Finished requests of the window, the newest first; with `before`, only older ones than that number.
    fn requests(&self, limit: u32, before: i64) -> fdo::Result<Vec<Past>> {
        let rows = lock(&self.hub.record).past(limit.min(500), before).map_err(oops)?;
        Ok(rows.into_iter().map(|p| (p.id, p.t, p.text, p.kind, p.claude)).collect())
    }

    /// One finished request of the window with its answer, steps and changes.
    fn request(&self, request: i64) -> fdo::Result<(Past, Rest)> {
        let rec = lock(&self.hub.record);
        let w = rec.whole(request).map_err(oops)?.ok_or_else(|| oops("There is no such finished request."))?;
        let changes = rec.changes_of(100, None, Some(request)).map_err(oops)?.into_iter().rev().map(row).collect();
        let p = w.past;
        Ok(((p.id, p.t, p.text, p.kind, p.claude), (w.answer, w.seconds, w.rating, w.note, w.steps, changes, w.workflow, w.for_claude)))
    }

    /// The whole run that a request belongs to, as JSON (see `runs::Run`): all requests that went on from one
    /// another, each step with its page and who decided it, and where and why it got stuck.
    async fn run(&self, request: i64) -> fdo::Result<String> {
        let (hub, sites) = (self.hub.clone(), self.sites.clone());
        apart(move || {
            let r = lock(&hub.record).whole_run(request).map_err(oops)?.ok_or_else(|| oops("There is no such request."))?;
            // Also one that is paused or was changed by hand.
            let w = hub.workflows.all(&agent::vocab().map_err(oops)?, &claude::MAY).into_iter().find(|w| w.name == r.workflow);
            let r = match &w {
                Some(w) => r.with(w, w.form.as_ref().and_then(|f| sites.read(&f.site)).as_ref()),
                None => r,
            };
            serde_json::to_string(&r).map_err(oops)
        })
        .await?
    }

    /// The last 100 runs of a workflow and its versions, as JSON (see `runs::History`).
    async fn runs(&self, workflow: String) -> fdo::Result<String> {
        let hub = self.hub.clone();
        apart(move || {
            let h = lock(&hub.record).history_of(&workflow, 100).map_err(oops)?;
            serde_json::to_string(&h).map_err(oops)
        })
        .await?
    }

    /// What is switched on: `files`, `documents`, `web`, `email`, `calendar`.
    fn areas(&self) -> Vec<String> {
        self.areas.clone()
    }

    /// `system`, `light` or `dark`, for both windows.
    fn look(&self) -> String {
        self.hub.style.get().into()
    }

    fn set_look(&self, look: &str) -> fdo::Result<()> {
        self.hub.style.set(look).map_err(oops)
    }

    /// The name under the user's mails; empty = none was given.
    fn signer(&self) -> String {
        self.hub.signer.get()
    }

    fn set_signer(&self, name: &str) -> fdo::Result<()> {
        self.hub.signer.set(name).map_err(oops)
    }

    /// Asks the user whether to undo a change of the history. Returns the number of the request.
    async fn undo(&self, change: i64, #[zbus(header)] header: Header<'_>, #[zbus(connection)] conn: &Connection) -> fdo::Result<i64> {
        let client = sender(&header)?;
        let program = program(conn, &client).await;
        let mut q = lock(&self.hub.queue);
        q.seen(&client, &program);
        let front = program == WINDOW;
        if q.full(&client, front) {
            return Err(fdo::Error::LimitsExceeded("Too many requests already wait. Try again later.".into()));
        }
        let rec = lock(&self.hub.record);
        let row = rec.changes(u32::MAX, None).map_err(oops)?.into_iter().find(|c| c.id == change && c.can_undo).ok_or_else(|| oops("This change cannot be undone."))?;
        let text = format!("Undo: {}", row.result);
        let id = rec.request(self.setup, &text, &program).map_err(oops)?;
        rec.undo_request(id, change).map_err(oops)?;
        q.push_undo(id, &client, &text, change, front);
        self.hub.tell(&q);
        self.wake.send(Wake::Look).map_err(oops)?;
        Ok(id)
    }

    /// `rating` is `good`, `wrong` or empty (takes the mark back); `note` says what it should have done.
    /// The mark also counts for the saved workflow of this request: wrong pauses it.
    fn rate(&self, request: i64, rating: &str, note: &str) -> fdo::Result<bool> {
        if !["good", "wrong", ""].contains(&rating) {
            return Err(fdo::Error::InvalidArgs("rating must be good, wrong or empty".into()));
        }
        let rec = lock(&self.hub.record);
        let ok = rec.rate(request, rating, note).map_err(oops)?;
        let helped = rec.reference(request).map_err(oops)?.is_some();
        let used = rec.workflow_of(request).map_err(oops)?.filter(|_| ok && !helped);
        drop(rec);
        if let Some((name, claude)) = used {
            self.hub.workflows.marked(&name, request, rating, claude).map_err(oops)?;
        }
        Ok(ok)
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, state: &str, text: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn step(emitter: &SignalEmitter<'_>, request: i64, n: u32, kind: &str, text: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn finished(emitter: &SignalEmitter<'_>, request: i64, kind: &str, text: &str) -> zbus::Result<()>;
    /// The question to the user about a change: `locked` (another change to the same file is not over),
    /// `waiting` (another question is open), `open`, `closed` (no window shows it), `answered`.
    #[zbus(signal)]
    async fn approval(emitter: &SignalEmitter<'_>, request: i64, state: &str, text: &str) -> zbus::Result<()>;
    /// A request asks the user: who asks (`model`, `claude`, `saved`), and the questions, each with up to
    /// 4 choices. See `Answer`.
    #[zbus(signal)]
    async fn asks(emitter: &SignalEmitter<'_>, request: i64, kind: &str, questions: Vec<(String, Vec<String>)>) -> zbus::Result<()>;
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
    let vault = Arc::new(vault::Vault::new(Box::new(vault::Desktop::default()), cfg_path.with_file_name("vault-sites")));
    let record = Record::open(&data.join("history.db"))?.guarded(vault.clone());
    let setup = record.setup(&setup_text(&cfg, &cfg_text))?;
    let folders: Vec<_> = cfg.folders.iter().map(|f| config::tilde(f)).collect();
    let guard = guard::Guard::new(&config::home(), &folders, &cfg.secret_names);
    let changes: Vec<_> = cfg.change_folders.iter().map(|f| config::tilde(f)).collect();
    if let Err(e) = guard.allow_changes(&changes) {
        // Reading still works, so go on without changes.
        eprintln!("change_folders: {e}. Files cannot be changed.");
        record.event(None, "changes off", &e)?;
    }
    if let Err(e) = guard.keep_in(&cfg_path.with_file_name("folders.yaml")) {
        eprintln!("Allowed folders: {e}. The assistant asks for each folder again.");
        record.event(None, "folders unreadable", &e)?;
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
    match browser::Browser::new(&cfg) {
        Some(Ok(b)) => {
            let mut b = b;
            b.vault = Some(vault.clone());
            let b = Arc::new(Mutex::new(b));
            // Claude reads there what a search found (D93). It starts with the first such page.
            acts.empty = cfg.claude.is_some().then(|| Arc::new(Mutex::new(lock(&b).second())));
            close_at_the_end(acts.empty.iter().cloned().chain([b.clone()]).collect())?;
            acts.browser = Some(b);
        }
        Some(Err(e)) => {
            eprintln!("Browser: {e}. Web pages cannot be opened.");
            record.event(None, "browser off", &e)?;
        }
        None => {}
    }
    acts.searx = search::Search::new(&cfg).map(|s| Arc::new(Mutex::new(s)));
    if let Some(s) = &acts.searx {
        // When this service is restarted, systemd starts the search program again too.
        search::stop_when_quiet(s);
    }
    let mail = match tool::Helper::new(cfg.email.as_ref(), cfg.email_settings.as_ref(), "himalaya.toml") {
        Some(Ok(_)) if !cfg.record_mail => Some(Err("mail text would be kept in the history; agree with `record_mail: true` in the settings".to_string())),
        m => m,
    };
    for (name, h, place) in [("Email", mail, &mut acts.mail), ("Calendar", tool::Helper::new(cfg.calendar.as_ref(), cfg.calendar_settings.as_ref(), "calendula.toml"), &mut acts.calendar)] {
        match h {
            Some(Ok(h)) => *place = Some(tool::Helper { ipv4_only: cfg.ipv4_only, ..h }),
            Some(Err(e)) => {
                eprintln!("{name}: {e}. It is off.");
                record.event(None, "helper off", &format!("{name}: {e}"))?;
            }
            None => {}
        }
    }
    acts.vault = Some(vault.clone());
    acts.logs = cfg.claude_logs.then(|| claude_logs::Logs { code: config::home().join(".claude/projects"), history: data.join("history.db") });
    let folders = acts.guard.clone();
    let shared = Arc::new(Mutex::new(record));
    let record = shared.clone();
    let (wake, inbox) = channel::<Wake>();
    let (out, events) = channel::<Event>();
    let state = Arc::new(Mutex::new(("off".to_string(), String::new())));
    let steps = Arc::new(Mutex::new(Steps::new()));
    let look = Mutex::new(wake.clone());
    let hub = Arc::new(Hub {
        offers: Default::default(),
        queue: Arc::default(),
        record: shared,
        events: out,
        look: Box::new(move || {
            let _ = lock(&look).send(Wake::Look);
        }),
        desk: Default::default(),
        asks: Default::default(),
        locks: Default::default(),
        question_program,
        backups,
        workflows: workflows::Store::new(data.join("workflows")).logged(record.clone()),
        style: look::Look::new(cfg_path.with_file_name("look")),
        signer: signer::Signer::new(cfg_path.with_file_name("name")),
        vault: vault.clone(),
    });
    let notes = Arc::new(sites::Store::new(data.join("workflows")));
    acts.sites = Some(notes.clone());
    let agent = Agent::new(cfg, acts, hub.clone())?;
    let service = Service { wake, hub: hub.clone(), setup, state: state.clone(), steps: steps.clone(), folders, claude: agent.claude().is_some(), teacher: agent.claude(), editing: Mutex::default(), proposal: Mutex::default(), areas: agent.areas(), vocab: agent::vocab()?, sites: notes };
    let conn = zbus::block_on(async { zbus::connection::Builder::session().allow_name_replacements(false).replace_existing_names(false).name("org.agentos.Agent1").serve_at(PATH, service).build().await }).map_err(|e| format!("D-Bus: {e}"))?;

    std::thread::spawn(move || {
        // Dropped after the agent, which stops the model server first.
        let _end = EndTogether;
        let mut agent = agent;
        loop {
            let job = {
                let mut q = lock(&hub.queue);
                let job = q.next();
                if job.is_some() {
                    hub.tell(&q);
                }
                job.map(|j| (q.program(&j.client).to_string(), j))
            };
            if let Some((program, job)) = job {
                agent.handle(job, program);
                agent.give_way();
                continue;
            }
            match inbox.recv_timeout(Duration::from_millis(300)) {
                Ok(Wake::Load) => {
                    lock(&hub.queue).go_on();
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
        let e = e.without(&vault);
        note(&mut lock(&steps), &e);
        // Kept for the list of past requests. Thinking is in the record of its turn.
        if let Event::Step(id, n, k, t) = &e
            && *k != "thinking"
            && let Err(e) = lock(&record).step(*id, *n, k, t)
        {
            eprintln!("{e}");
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
                Event::Asks(id, c) => Service::asks(&emitter, *id, &c.kind, c.questions.clone()).await,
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

/// When systemd stops the service, Firefox closes first as its own menu does it. Must be called before
/// other threads start: they take over that the signals wait for this one.
fn close_at_the_end(all: Vec<browser::Shared>) -> Result<(), String> {
    // SAFETY: the set is made by sigemptyset before it is used, and lives as long as the calls.
    let set = unsafe {
        let mut s = std::mem::zeroed();
        libc::sigemptyset(&mut s);
        libc::sigaddset(&mut s, libc::SIGTERM);
        libc::sigaddset(&mut s, libc::SIGINT);
        if libc::pthread_sigmask(libc::SIG_BLOCK, &s, std::ptr::null_mut()) != 0 {
            return Err("the stop signal cannot be handled".into());
        }
        s
    };
    std::thread::spawn(move || {
        let mut n = 0;
        // SAFETY: both point to valid values of this thread.
        unsafe { libc::sigwait(&set, &mut n) };
        // Something may be loading. After a moment the window just ends with us.
        let t = std::time::Instant::now();
        for b in &all {
            while t.elapsed() < Duration::from_secs(3) {
                match b.try_lock() {
                    Ok(mut b) => {
                        b.stop();
                        break;
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }
        std::process::exit(0);
    });
    Ok(())
}

fn note(steps: &mut Steps, e: &Event) {
    match e {
        // It comes after the end of its request.
        Event::Step(_, _, "workflow", _) => {}
        Event::Step(id, n, k, t) => {
            // Thinking grows; the newest text replaces the older one.
            steps.retain(|s| !(*k == "thinking" && (s.0, s.1, s.2.as_str()) == (*id, *n, *k)));
            steps.push((*id, *n, k.to_string(), t.clone()));
        }
        Event::Finished(id, ..) => steps.retain(|s| s.0 != *id),
        _ => {}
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
