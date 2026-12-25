//! The connection to agentos-agentd. D-Bus starts the service when the first call needs it.

use cosmic::iced::Subscription;
use cosmic::iced::futures::channel::mpsc::Sender;
use futures_util::{SinkExt, StreamExt, stream};
use zbus::proxy;

#[proxy(interface = "org.agentos.Agent1", default_service = "org.agentos.Agent1", default_path = "/org/agentos/Agent1")]
pub trait Agent {
    fn ask(&self, text: &str) -> zbus::Result<i64>;
    fn ask_claude(&self, text: &str) -> zbus::Result<i64>;
    fn claude(&self) -> zbus::Result<bool>;
    fn workflows(&self) -> zbus::Result<Vec<Saved>>;
    fn forget_workflow(&self, name: &str) -> zbus::Result<bool>;
    fn cancel(&self, request: i64) -> zbus::Result<bool>;
    fn load(&self) -> zbus::Result<()>;
    /// An empty text = "You decide".
    fn answer(&self, request: i64, text: &str) -> zbus::Result<()>;
    fn asking(&self) -> zbus::Result<Vec<Asking>>;
    fn status(&self) -> zbus::Result<(String, String)>;
    fn lost(&self) -> zbus::Result<Vec<(i64, String)>>;
    fn rate(&self, request: i64, rating: &str, note: &str) -> zbus::Result<bool>;
    fn unfinished(&self) -> zbus::Result<Vec<(i64, String, u32)>>;
    fn steps(&self) -> zbus::Result<Vec<(i64, u32, String, String)>>;
    fn questions(&self) -> zbus::Result<Vec<Asked>>;
    fn show_question_of(&self, request: i64, token: &str) -> zbus::Result<bool>;
    fn folders(&self) -> zbus::Result<(Vec<String>, Vec<String>)>;
    fn history(&self, limit: u32) -> zbus::Result<Vec<Row>>;
    fn undo(&self, change: i64) -> zbus::Result<i64>;
}

/// A change: number, time, action, what, state, result, can be undone, request.
pub type Row = (i64, i64, String, String, String, String, bool, String);

/// A saved workflow: name, title, when to use it, its steps, how often it was used, marked good, marked wrong.
pub type Saved = (String, String, String, String, u32, u32, u32);

/// A request that waits: number, state (`open`, `closed`, `waiting` = another question is open,
/// `locked` = another change to the same file is not over), and what the user is asked.
pub type Asked = (i64, String, String);

/// What a model asks the user in words: request, question, up to 4 choices.
pub type Asking = (i64, String, Vec<String>);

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
    /// The model asks the user: request, question, choices.
    Asks(i64, String, Vec<String>),
}

impl Update {
    /// The request that a signal is about.
    pub fn request(&self) -> Option<i64> {
        match self {
            Update::Step(id, ..) | Update::Finished(id, ..) | Update::Queued(id, _) | Update::Asks(id, ..) => Some(*id),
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
        e => e.to_string(),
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

async fn follow(out: &mut Sender<Update>) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let agent = AgentProxy::new(&conn).await?;
    // One stream for all signals keeps their order.
    let signals = agent.inner().receive_all_signals().await?.map(Item::Signal);
    let owner = agent.inner().receive_owner_changed().await?.map(|o| Item::Owner(o.is_some()));
    let mut items = stream::select(signals, owner);
    let here = async |out: &mut Sender<Update>| -> zbus::Result<()> {
        let (state, text) = agent.status().await?;
        let before = Before { requests: agent.unfinished().await?, steps: agent.steps().await?, questions: agent.questions().await?, asking: agent.asking().await?, folders: agent.folders().await?, claude: agent.claude().await.unwrap_or(false) };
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
                    Some("Asks") => body.deserialize().map(|(id, q, o)| Update::Asks(id, q, o))?,
                    Some("Finished") => body.deserialize().map(|(id, k, t)| Update::Finished(id, k, t))?,
                    _ => continue,
                }
            }
        };
        let _ = out.send(update).await;
    }
    Ok(())
}
