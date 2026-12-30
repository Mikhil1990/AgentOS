//! The connection to agentos-agentd. D-Bus starts the service when the first call needs it.

use cosmic::iced::Subscription;
use cosmic::iced::futures::channel::mpsc::Sender;
use futures_util::{SinkExt, StreamExt, stream};
use zbus::proxy;

#[proxy(interface = "org.agentos.Agent1", default_service = "org.agentos.Agent1", default_path = "/org/agentos/Agent1")]
pub trait Agent {
    fn ask(&self, text: &str) -> zbus::Result<i64>;
    fn ask_claude(&self, text: &str) -> zbus::Result<i64>;
    /// `after` = the request that these words go on from, 0 = a new one; `reference` = a workflow that helps.
    fn send(&self, after: i64, text: &str, claude: bool, reference: &str) -> zbus::Result<i64>;
    /// The thread of a request up to it: number, words, whether the user typed them below the one before. And
    /// the workflow that helps the last one.
    fn thread(&self, request: i64) -> zbus::Result<(Vec<(i64, String, bool)>, String)>;
    /// The whole thread goes; returns its requests.
    fn delete(&self, request: i64) -> zbus::Result<Vec<i64>>;
    fn save_way(&self, request: i64, version: bool) -> zbus::Result<()>;
    /// What was done before a request broke off; empty = it cannot go on.
    fn stopped(&self, request: i64) -> zbus::Result<String>;
    fn go_on(&self, request: i64) -> zbus::Result<i64>;
    /// The same with words of the user about what to do.
    fn go_on_with(&self, request: i64, text: &str) -> zbus::Result<i64>;
    /// It waits for the user before its next step. False = it has not started, or waits already.
    fn pause(&self, request: i64) -> zbus::Result<bool>;
    /// How a request goes on that is stuck or paused: `told` with a text, `claude` or `myself`.
    fn fix(&self, request: i64, how: &str, text: &str) -> zbus::Result<()>;
    /// Saves what the user said to a run (number `n`) for a page, or for the whole workflow; `keep` false = never
    /// ask about it again. Returns the version and what is wrong.
    #[allow(clippy::too_many_arguments)]
    fn remember(&self, request: i64, n: i64, keep: bool, base: i64, page: &str, instead: u32, text: &str) -> zbus::Result<(i64, Vec<(String, String)>)>;
    fn claude(&self) -> zbus::Result<bool>;
    /// The same request once more; with the workflow that was chosen for it.
    fn again(&self, request: i64, claude: bool) -> zbus::Result<i64>;
    /// The saved workflows, as JSON (see `flows::Flow`).
    fn workflows(&self) -> zbus::Result<String>;
    /// One workflow for the editor, as JSON (see `edit::Shown`).
    fn workflow(&self, name: &str) -> zbus::Result<String>;
    /// The changed texts as JSON, and the version that was changed. Returns the newest version, and what is
    /// wrong, each with its place; then nothing was saved.
    fn save_workflow(&self, name: &str, base: i64, text: &str) -> zbus::Result<(i64, Vec<(String, String)>)>;
    /// Claude changes a workflow as the words say, up from this version. Returns `wish::Reply` as JSON; nothing is saved.
    /// `said`: its questions about this request until now, with the answers.
    fn edit_with_claude(&self, name: &str, base: i64, request: &str, said: Vec<(String, String)>) -> zbus::Result<String>;
    fn stop_edit(&self) -> zbus::Result<bool>;
    /// Saves the proposal with this number. Returns the new version.
    fn accept_edit(&self, name: &str, proposal: i64) -> zbus::Result<i64>;
    /// The versions with their differences, as JSON (see `edit::Version`).
    fn versions(&self, name: &str) -> zbus::Result<String>;
    fn go_back(&self, name: &str, base: i64, n: i64) -> zbus::Result<(i64, Vec<(String, String)>)>;
    /// Starts exactly this workflow. Returns the number of the request and its text.
    fn run_workflow(&self, name: &str, claude: bool, inputs: Vec<(String, String)>, answers: Vec<(String, String)>) -> zbus::Result<(i64, String)>;
    fn forget_workflow(&self, name: &str) -> zbus::Result<bool>;
    /// Host and text of what was learned about the pages of web sites.
    fn sites(&self) -> zbus::Result<Vec<(String, String)>>;
    fn forget_site(&self, host: &str) -> zbus::Result<bool>;
    /// What is wrong with the keyring, and the saved values: key, secret, value (not of a secret one), sites that may get it.
    fn my_data(&self) -> zbus::Result<(String, Vec<Datum>)>;
    fn set_data(&self, key: &str, value: &str) -> zbus::Result<()>;
    /// This window wrote a secret value into the keyring; false = the service does not find it.
    fn data_written(&self, key: &str) -> zbus::Result<bool>;
    fn forget_data(&self, key: &str) -> zbus::Result<bool>;
    fn ask_again_for(&self, key: &str) -> zbus::Result<()>;
    /// A file with such values: its path and the keys that are not saved, each with whether it is secret.
    fn data_offer(&self) -> zbus::Result<(String, Vec<(String, bool)>)>;
    fn take_data(&self, keys: Vec<String>) -> zbus::Result<u32>;
    fn cancel(&self, request: i64) -> zbus::Result<bool>;
    fn load(&self) -> zbus::Result<()>;
    /// One answer for each question; true = always use it.
    fn answer(&self, request: i64, answers: Vec<(String, bool)>) -> zbus::Result<()>;
    fn set_workflow(&self, name: &str, state: &str) -> zbus::Result<bool>;
    fn asking(&self) -> zbus::Result<Vec<Asking>>;
    fn status(&self) -> zbus::Result<(String, String)>;
    fn lost(&self) -> zbus::Result<Vec<(i64, String)>>;
    fn rate(&self, request: i64, rating: &str, note: &str) -> zbus::Result<bool>;
    fn unfinished(&self) -> zbus::Result<Vec<(i64, String, u32)>>;
    fn steps(&self) -> zbus::Result<Vec<(i64, u32, String, String)>>;
    fn questions(&self) -> zbus::Result<Vec<Asked>>;
    fn show_question_of(&self, request: i64, token: &str) -> zbus::Result<bool>;
    fn folders(&self) -> zbus::Result<(Vec<String>, Vec<String>)>;
    /// Named as `folders` names it; `change` = it may still be read.
    fn remove_folder(&self, folder: &str, change: bool) -> zbus::Result<bool>;
    fn history(&self, limit: u32) -> zbus::Result<Vec<Row>>;
    fn undo(&self, change: i64) -> zbus::Result<i64>;
    /// Finished requests, the newest first; `before` = only older ones than that number, 0 = all.
    fn requests(&self, limit: u32, before: i64) -> zbus::Result<Vec<Past>>;
    fn request(&self, request: i64) -> zbus::Result<(Past, Rest)>;
    /// The whole run that a request belongs to, as JSON (see `process::Run`).
    fn run(&self, request: i64) -> zbus::Result<String>;
    /// The runs and versions of a workflow, as JSON (see `history::History`).
    fn runs(&self, workflow: &str) -> zbus::Result<String>;
    fn areas(&self) -> zbus::Result<Vec<String>>;
    fn look(&self) -> zbus::Result<String>;
    fn set_look(&self, look: &str) -> zbus::Result<()>;
    /// The name under the user's mails; empty = none.
    fn signer(&self) -> zbus::Result<String>;
    fn set_signer(&self, name: &str) -> zbus::Result<()>;
}

/// The settings of the desktop, for its light or dark look.
#[proxy(interface = "org.freedesktop.portal.Settings", default_service = "org.freedesktop.portal.Desktop", default_path = "/org/freedesktop/portal/desktop")]
trait Desktop {
    fn read_one(&self, group: &str, key: &str) -> zbus::Result<zbus::OwnedVariant>;
    #[zbus(signal)]
    fn setting_changed(&self, group: String, key: String, value: zbus::OwnedVariant) -> zbus::Result<()>;
}

pub type Datum = (String, bool, String, Vec<String>);

/// A finished request: number, time, text, how it ended, Claude did it.
pub type Past = (i64, i64, String, String, bool);

/// The rest of it: answer or error, seconds, mark, note, steps (number, kind, text), changes,
/// the saved workflow, and whether Claude could do it.
pub type Rest = (String, f64, String, String, Vec<(u32, String, String)>, Vec<Row>, String, bool);

/// A change: number, time, action, what, state, result, can be undone, request.
pub type Row = (i64, i64, String, String, String, String, bool, String);

/// A request that waits: number, state (`open`, `closed`, `waiting` = another question is open,
/// `locked` = another change to the same file is not over), and what the user is asked.
pub type Asked = (i64, String, String);

/// What a request asks the user in words: request, who asks (`model`, `claude`, `saved` = a saved workflow
/// needs it, `stuck` and `paused` = the run waits, see `fix`, `secret` = the value under the key in place of the choices, `vault` = which of two values is right), and the
/// questions, each with up to 4 choices.
pub type Asking = (i64, String, Vec<(String, Vec<String>)>);

/// What the service knows when a window opens.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// Unfinished requests of an earlier window: number, text, how many are before it.
    pub requests: Vec<(i64, String, u32)>,
    pub steps: Vec<(i64, u32, String, String)>,
    pub questions: Vec<Asked>,
    pub asking: Vec<Asking>,
    /// Folders that may be read, and that may be changed.
    pub folders: (Vec<String>, Vec<String>),
    /// Claude can be asked.
    pub claude: bool,
    /// What is switched on, and the chosen look.
    pub areas: Vec<String>,
    pub look: String,
    pub signer: String,
}

#[derive(Clone, Debug)]
pub enum Update {
    /// The service runs: its proxy, state and text.
    Here(AgentProxy<'static>, String, String, Before),
    Gone(String),
    State(String, String),
    Step(i64, u32, String, String),
    Finished(i64, String, String),
    /// Request and how many are before it; 0 = it runs now.
    Queued(i64, u32),
    /// Request, state (as in `Asked`, or `answered`) and what the user is asked.
    Approval(i64, String, String),
    Asks(Asking),
}

impl Update {
    /// The request that a signal is about.
    pub fn request(&self) -> Option<i64> {
        match self {
            Update::Step(id, ..) | Update::Finished(id, ..) | Update::Queued(id, _) | Update::Asks((id, ..)) => Some(*id),
            _ => None,
        }
    }
}

const MISSING: &str = "It is not installed. Run scripts/install.sh.";

/// The error without the D-Bus names around it.
pub fn plain(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, ..) if name.ends_with(".ServiceUnknown") => MISSING.into(),
        zbus::Error::FDO(e) if matches!(*e, zbus::fdo::Error::ServiceUnknown(_)) => MISSING.into(),
        zbus::Error::MethodError(name, text, _) => text.unwrap_or_else(|| name.to_string()),
        e => {
            let t = e.to_string();
            match t.split_once(": ") {
                Some((name, text)) if name.starts_with("org.freedesktop.DBus.Error.") => text.into(),
                _ => t,
            }
        }
    }
}

enum Item {
    Signal(zbus::Message),
    Owner(bool),
}

pub fn updates() -> Subscription<Update> {
    Subscription::run(|| {
        cosmic::iced::stream::channel(100, async move |mut out: Sender<Update>| {
            loop {
                let why = match follow(&mut out).await {
                    Ok(()) => String::new(),
                    Err(e) => plain(e),
                };
                let _ = out.send(Update::Gone(why)).await;
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        })
    })
}

/// Is the desktop dark? Says it at the start and with every change. Only a clear "dark" counts: GNOME
/// says "default" for its light look, and a desktop without this service is taken as light.
pub fn desktop_dark() -> Subscription<bool> {
    Subscription::run(|| {
        cosmic::iced::stream::channel(4, async move |mut out: Sender<bool>| {
            let _ = follow_desktop(&mut out).await;
            std::future::pending::<()>().await;
        })
    })
}

async fn follow_desktop(out: &mut Sender<bool>) -> zbus::Result<()> {
    const PLACE: (&str, &str) = ("org.freedesktop.appearance", "color-scheme");
    let dark = |v: &zbus::OwnedVariant| v.downcast_ref::<u32>().is_ok_and(|v| v == 1);
    let desktop = DesktopProxy::new(&zbus::Connection::session().await?).await?;
    let mut changes = desktop.receive_setting_changed().await?;
    let _ = out.send(desktop.read_one(PLACE.0, PLACE.1).await.is_ok_and(|v| dark(&v))).await;
    while let Some(c) = changes.next().await {
        let a = c.args()?;
        if (a.group.as_str(), a.key.as_str()) == PLACE {
            let _ = out.send(dark(&a.value)).await;
        }
    }
    Ok(())
}

async fn follow(out: &mut Sender<Update>) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let agent = AgentProxy::new(&conn).await?;
    // One stream for all signals keeps their order.
    let signals = agent.inner().receive_all_signals().await?.map(Item::Signal);
    let owner = agent.inner().receive_owner_changed().await?.map(|o| Item::Owner(o.is_some()));
    let mut items = stream::select(signals, owner);
    let here = async |out: &mut Sender<Update>| -> zbus::Result<()> {
        let (state, text) = agent.status().await?;
        let before = Before { requests: agent.unfinished().await?, steps: agent.steps().await?, questions: agent.questions().await?, asking: agent.asking().await?, folders: agent.folders().await?, claude: agent.claude().await.unwrap_or(false), areas: agent.areas().await?, look: agent.look().await?, signer: agent.signer().await? };
        let _ = out.send(Update::Here(agent.clone(), state, text, before)).await;
        Ok(())
    };
    here(out).await?;
    while let Some(item) = items.next().await {
        let update = match item {
            Item::Owner(true) => {
                here(out).await?;
                continue;
            }
            Item::Owner(false) => Update::Gone(String::new()),
            Item::Signal(m) => {
                let (head, body) = (m.header(), m.body());
                match head.member().map(|m| m.as_str()) {
                    Some("StateChanged") => body.deserialize().map(|(s, t)| Update::State(s, t))?,
                    Some("Step") => body.deserialize().map(|(id, n, k, t)| Update::Step(id, n, k, t))?,
                    Some("Queued") => body.deserialize().map(|(id, n)| Update::Queued(id, n))?,
                    Some("Approval") => body.deserialize().map(|(id, s, t)| Update::Approval(id, s, t))?,
                    Some("Asks") => body.deserialize().map(|(id, k, q)| Update::Asks((id, k, q)))?,
                    Some("Finished") => body.deserialize().map(|(id, k, t)| Update::Finished(id, k, t))?,
                    _ => continue,
                }
            }
        };
        let _ = out.send(update).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_shown_without_its_dbus_name() {
        let e = |e: zbus::fdo::Error| plain(zbus::Error::FDO(Box::new(e)));
        assert_eq!(e(zbus::fdo::Error::Failed("Stopped: by you.".into())), "Stopped: by you.");
        assert_eq!(e(zbus::fdo::Error::ServiceUnknown("x".into())), MISSING);
    }
}
