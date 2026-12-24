//! The connection to agentos-agentd. D-Bus starts the service when the first call needs it.

use cosmic::iced::Subscription;
use cosmic::iced::futures::channel::mpsc::Sender;
use futures_util::{SinkExt, StreamExt, stream};
use zbus::proxy;

#[proxy(interface = "org.agentos.Agent1", default_service = "org.agentos.Agent1", default_path = "/org/agentos/Agent1")]
pub trait Agent {
    fn ask(&self, text: &str) -> zbus::Result<i64>;
    fn cancel(&self, request: i64) -> zbus::Result<bool>;
    fn load(&self) -> zbus::Result<()>;
    fn new_topic(&self) -> zbus::Result<()>;
    fn status(&self) -> zbus::Result<(String, String)>;
    fn lost(&self) -> zbus::Result<Vec<(i64, String)>>;
    fn rate(&self, request: i64, rating: &str, note: &str) -> zbus::Result<bool>;
}

#[derive(Clone, Debug)]
pub enum Update {
    /// The service runs: its proxy, state and text.
    Here(AgentProxy<'static>, String, String),
    Gone(String),
    State(String, String),
    Step(i64, u32, String, String),
    Finished(i64, String, String),
    /// Request and how many are before it; 0 = it runs now.
    Queued(i64, u32),
}

impl Update {
    /// The request that a signal is about.
    pub fn request(&self) -> Option<i64> {
        match self {
            Update::Step(id, ..) | Update::Finished(id, ..) | Update::Queued(id, _) => Some(*id),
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
        let _ = out.send(Update::Here(agent.clone(), state, text)).await;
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
                    Some("Finished") => body.deserialize().map(|(id, k, t)| Update::Finished(id, k, t))?,
                    _ => continue,
                }
            }
        };
        let _ = out.send(update).await;
    }
    Ok(())
}
