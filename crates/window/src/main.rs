//! agentos: the window (D62, D88). Requests and pages stand in the sidebar; the right side shows one of
//! them: its steps, a question, the answer. It only talks to agentos-agentd over D-Bus and never runs
//! an action itself.

mod art;
mod data;
mod edit;
mod fix;
mod flow;
mod flows;
mod history;
mod home;
mod pages;
mod process;
mod request;
mod service;
mod sidebar;
mod start;
mod thread;
mod time;
mod wish;

use std::time::{Duration, Instant};

use cosmic::app::{Core, CosmicFlags, Settings, Task};
use cosmic::iced::keyboard::{self, Key};
use cosmic::iced::{Alignment, Event, Length, Size, Subscription, event, window};
use cosmic::prelude::*;
use cosmic::widget::{self, Id, button, text, text_input};
use cosmic::{dbus_activation, executor, theme};

use request::{Card, Entry, Step};
use service::{AgentProxy, Update};

/// How an entry ended that the service did not finish.
const LOST: &str = "interrupted";
/// Said before the click, because the click is the yes.
const TO_CLAUDE: &str = "Your request, and the public web pages that Claude finds for it, go to Anthropic. Text from your files, your mail, your calendar and pages where you may be signed in goes there only after you said yes to it.";
const ANSWER_TO_CLAUDE: &str = "Your answer goes to Anthropic.";
const WIDTH: f32 = 760.0;
/// The first screen has cards beside each other.
const HOME: f32 = 900.0;
/// Past requests that are read at a time.
const PAST: u32 = 60;
const LOOKS: [&str; 3] = ["system", "light", "dark"];

/// The light look of libcosmic, with a whiter background (D108).
fn light() -> cosmic::Theme {
    use cosmic::cosmic_theme::{ThemeBuilder, palette::Srgba};
    let grey = |v: f32| Srgba::new(v, v, v, 1.0);
    cosmic::Theme::custom(std::sync::Arc::new(ThemeBuilder::light().bg_color(grey(0.965)).primary_container_bg(grey(1.0)).build()))
}

fn main() -> cosmic::iced::Result {
    let settings = Settings::default().size(Size::new(1000.0, 680.0)).size_limits(cosmic::iced::Limits::NONE.min_width(360.0).min_height(360.0)).default_icon_theme("Adwaita").theme(light());
    cosmic::app::run_single_instance::<App>(settings, Flags)
}

#[derive(Clone, Debug)]
pub struct Flags;
impl CosmicFlags for Flags {
    type SubCommand = String;
    type Args = Vec<String>;
}

/// What the right side shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    New,
    Request(usize),
    Workflows,
    /// The runs of the workflow in `runs_of`.
    Runs,
    /// The workflow in `edit`.
    Edit,
    /// The form that starts the workflow in `start`.
    Start,
    Changes,
    Data,
    Settings,
}

#[derive(Clone, Debug)]
pub enum Message {
    Go(Page),
    /// The first screen, with the focus in the request box.
    New,
    /// An example goes into the request box.
    Example(&'static str),
    /// Shows a request of this window, or a past one by its number.
    Show(usize),
    Open(i64),
    Whole(usize, Result<(service::Past, service::Rest), String>),
    Past(Result<Vec<service::Past>, String>),
    /// Reads more past requests.
    Older,
    MorePast(Result<Vec<service::Past>, String>),
    Input(String),
    Send,
    /// Claude does what stands in the request box.
    AskClaude,
    /// The workflow to help the next request, by its place in the list; and the same from its card.
    Reference(usize),
    Refer(String),
    Thread(usize, Result<(Vec<thread::Read>, String), String>),
    /// Shows or hides the steps of an earlier turn.
    EarlierSteps(usize, usize),
    /// Delete the thread of an entry; false = ask first.
    Delete(usize, bool),
    Keep2(usize),
    Deleted(usize, Result<Vec<i64>, String>),
    /// Saves the longer way: a new version (true) or a new workflow (false); none = do not.
    SaveWay(usize, Option<bool>),
    WaySaved(usize, Result<(), String>),
    /// The same request once more; true = Claude does it.
    Again(usize, bool),
    Asked(usize, Result<i64, String>),
    /// What a request had done before it broke off; empty = it cannot go on.
    Stopped(usize, Result<String, String>),
    Continue(usize),
    /// What is typed for a run that is stuck, and how it goes on.
    Tell(usize, cosmic::widget::text_editor::Action),
    Fix(usize, fix::How),
    Fixed(usize, fix::How, Result<(), String>),
    Pause(usize),
    Paused(usize, Result<bool, String>),
    /// What the user said to a run becomes an instruction for the next ones.
    Rem(usize, fix::Rem),
    /// The Tab key in a text of several lines.
    Next,
    /// Stops a request, or takes it out of the queue.
    Stop(i64),
    Load,
    /// Requests that a stop of the service left undone.
    Lost(Vec<(i64, String)>),
    /// A question of the card: its text field, a choice (empty = "You decide" or "It is in my request"),
    /// and whether to use the answer always.
    Reply(usize, usize, String),
    Pick(usize, usize, String),
    Keep(usize, usize, bool),
    /// Sends the card.
    Answer(usize),
    Answered(usize, Result<(), String>),
    /// A key from 1 to 4 while no text field is active.
    Choice(usize),
    Steps(usize),
    /// Answer or Process; the data of the run; a card of it opens or closes.
    Tab(usize, bool),
    Run(usize, Result<String, String>),
    Part(usize, usize),
    /// The run history of a workflow: name and title; its data; one run of it (request, text, end, Claude).
    Runs(String, String),
    History(Result<String, String>),
    OpenRun(i64, String, String, bool),
    ShowAll(usize),
    Mark(usize, &'static str),
    Note(usize, String),
    SaveNote(usize),
    Marked(usize, Result<bool, String>),
    Service(Update),
    /// Opens the window of a request's question: first a token for the focus, then the call.
    ShowQuestion(i64),
    Token(i64, Option<String>),
    Rows(Result<Vec<service::Row>, String>),
    Undo(i64),
    /// The saved workflows, and which kind of them is shown.
    Saved(Result<String, String>),
    Kind(&'static str),
    Forget(String),
    /// The editor of a workflow.
    Edit(edit::Say),
    /// The form that starts one.
    Start(start::Say),
    /// The page "My data", and a secret value that a request asks for.
    Data(data::Say),
    Folders(Result<(Vec<String>, Vec<String>), String>),
    /// The folder, and whether only changes in it end.
    RemoveFolder(String, bool),
    /// A workflow is `new` (used again) or `paused`.
    State(String, &'static str),
    /// What was learned about web sites, and to remove one of them.
    Sites(Result<Vec<(String, String)>, String>),
    ForgetSite(String),
    /// Claude does the request once more that a workflow got wrong.
    Improve(String),
    /// The place in `LOOKS`.
    Look(usize),
    LookSaved(Result<(), String>),
    /// The name under mails, while it is typed; then Enter or "Save".
    Signer(String),
    SaveSigner,
    SignerSaved(Result<(), String>),
    /// The desktop is dark, or not.
    Desktop(bool),
    Opened,
    Sidebar,
    Tick,
    Nothing,
}

pub struct App {
    core: Core,
    agent: Option<AgentProxy<'static>>,
    /// `none` while the service is away; else as the service says.
    state: String,
    state_text: String,
    page: Page,
    input: String,
    input_id: Id,
    list_id: Id,
    note_id: Id,
    /// The requests of this window, and past ones that were opened.
    entries: Vec<Entry>,
    /// Finished requests, the newest first.
    past: Vec<service::Past>,
    /// There are older ones.
    older: bool,
    /// Signals that came before the answer to `Ask` said whose they are.
    early: Vec<Update>,
    /// The requests that wait for the user or for a file, also those of other programs.
    asked: Vec<service::Asked>,
    /// Folders that may be read, and that may be changed.
    folders: (Vec<String>, Vec<String>),
    folders_problem: String,
    /// What is switched on.
    areas: Vec<String>,
    /// The chosen look; what the desktop has.
    look: String,
    look_problem: String,
    /// The name under mails, and what became of it.
    signer: String,
    signer_note: String,
    desktop_dark: bool,
    history: Vec<service::Row>,
    history_problem: String,
    /// The service can ask Claude.
    claude: bool,
    workflows: Vec<flows::Flow>,
    kind: &'static str,
    workflows_problem: String,
    sites: Vec<(String, String)>,
    /// The workflow whose runs are shown: name, title, and the runs when they are read.
    runs_of: (String, String),
    runs: Option<history::History>,
    runs_problem: String,
    edit: Option<edit::Edit>,
    edit_problem: String,
    start: Option<start::Start>,
    start_problem: String,
    data: data::Data,
    /// The titles of the workflows that can help a request, "None" first; their names beside them.
    references: (Vec<String>, Vec<String>),
    /// The name of the chosen one; empty = none.
    reference: String,
}

impl App {
    fn add(&mut self, id: Option<i64>, request: String) -> usize {
        self.entries.push(Entry::new(id, request));
        self.entries.len() - 1
    }

    /// Why an entry waits, if it stepped aside: the state, and what is asked.
    fn waits(&self, e: &Entry) -> Option<(&str, &str)> {
        self.asked.iter().find(|a| Some(a.0) == e.id).map(|a| (a.1.as_str(), a.2.as_str()))
    }

    /// One of our requests runs or waits.
    fn unfinished(&self) -> bool {
        self.entries.iter().any(|e| e.end.is_none())
    }

    /// The entry that is shown.
    fn shown(&self) -> Option<&Entry> {
        if let Page::Request(i) = self.page { self.entries.get(i) } else { None }
    }

    /// Calls the service without blocking the window.
    fn call<T: Send + 'static, F>(&self, f: impl FnOnce(AgentProxy<'static>) -> F, done: impl FnOnce(Result<T, String>) -> Message + Send + 'static) -> Task<Message>
    where
        F: Future<Output = zbus::Result<T>> + Send + 'static,
    {
        match &self.agent {
            Some(a) => {
                let f = f(a.clone());
                cosmic::task::future(async move { done(f.await.map_err(service::plain)) })
            }
            None => cosmic::task::message(done(Err("The AgentOS service is not running.".into()))),
        }
    }

    /// Changes a workflow, then reads them all again.
    fn workflow<F>(&self, f: impl FnOnce(AgentProxy<'static>) -> F + Send + 'static) -> Task<Message>
    where
        F: Future<Output = zbus::Result<bool>> + Send + 'static,
    {
        self.call(
            |a| async move {
                f(a.clone()).await?;
                a.workflows().await
            },
            Message::Saved,
        )
    }

    /// A question that the entry asks now.
    fn question(&mut self, i: usize, k: usize) -> Option<&mut request::Asked> {
        self.entries.get_mut(i)?.asks.as_mut()?.questions.get_mut(k)
    }

    fn load(&self) -> Task<Message> {
        self.call(|a| async move { a.load().await }, |_| Message::Nothing)
    }

    fn to_start(&self) -> Task<Message> {
        cosmic::iced::widget::operation::snap_to(self.list_id.clone(), cosmic::iced::widget::scrollable::RelativeOffset::START)
    }

    fn to_end(&self) -> Task<Message> {
        cosmic::iced::widget::operation::snap_to_end(self.list_id.clone())
    }

    fn focus(&self) -> Task<Message> {
        text_input::focus(self.input_id.clone())
    }

    /// The entry a signal is about; `None` for the requests of other programs.
    fn entry(&mut self, id: i64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == Some(id))
    }

    /// Shows a page, and reads what it needs.
    fn go(&mut self, page: Page) -> Task<Message> {
        // A thread keeps the workflow that helps it; a new request starts without one.
        match page {
            Page::Request(i) => self.reference = self.entries.get(i).map_or(String::new(), |e| e.reference.clone()),
            Page::New if self.page != Page::New => self.reference.clear(),
            _ => {}
        }
        self.page = page;
        // What is typed or shown there does not stay.
        self.data = Default::default();
        // In a narrow window the sidebar lies over the page.
        if self.core.is_condensed() {
            self.core.nav_bar_set_toggled(false);
        }
        let top = self.to_start();
        let read = match page {
            Page::Workflows => Task::batch([self.read_flows(), self.call(|a| async move { a.sites().await }, Message::Sites)]),
            Page::Runs => self.read_runs(),
            Page::Edit | Page::Start => Task::none(),
            Page::Changes => self.read_changes(),
            Page::Data => {
                data::lock();
                self.read_data()
            }
            Page::Request(i) => Task::batch([self.read_whole(i), self.read_run(i), self.read_flows()]),
            // A yes in the question window may have added one.
            Page::New => Task::batch([self.call(|a| async move { a.folders().await }, Message::Folders), self.read_flows()]),
            Page::Settings => self.call(|a| async move { a.folders().await }, Message::Folders),
        };
        Task::batch([top, read])
    }

    fn read_flows(&self) -> Task<Message> {
        self.call(|a| async move { a.workflows().await }, Message::Saved)
    }

    fn read_runs(&self) -> Task<Message> {
        let name = self.runs_of.0.clone();
        self.call(move |a| async move { a.runs(&name).await }, Message::History)
    }

    fn read_changes(&self) -> Task<Message> {
        self.call(|a| async move { a.history(100).await }, Message::Rows)
    }

    fn read_past(&self) -> Task<Message> {
        self.call(|a| async move { a.requests(PAST, 0).await }, Message::Past)
    }

    /// Answer, steps and changes of a finished request, as the service keeps them.
    fn read_whole(&self, i: usize) -> Task<Message> {
        match &self.entries[i] {
            Entry { id: Some(id), end: Some(_), undo: false, .. } => {
                let id = *id;
                Task::batch([self.call(move |a| async move { a.request(id).await }, move |r| Message::Whole(i, r)), self.call(move |a| async move { a.stopped(id).await }, move |r| Message::Stopped(i, r)), self.call(move |a| async move { thread::read(a, id).await }, move |r| Message::Thread(i, r))])
            }
            _ => Task::none(),
        }
    }

    /// The run of a request, when its Process tab is open.
    fn read_run(&self, i: usize) -> Task<Message> {
        match self.entries.get(i) {
            Some(Entry { process: true, .. }) => self.load_run(i),
            _ => Task::none(),
        }
    }

    fn load_run(&self, i: usize) -> Task<Message> {
        match self.entries.get(i) {
            Some(Entry { id: Some(id), .. }) => {
                let id = *id;
                self.call(move |a| async move { a.run(id).await }, move |r| Message::Run(i, r))
            }
            _ => Task::none(),
        }
    }

    /// The request that the box goes on from: the one that is shown, when it is over.
    fn goes_on(&self) -> Option<usize> {
        match self.page {
            Page::Request(i) => self.entries.get(i).filter(|e| e.id.is_some() && !e.undo && e.end.is_some()).map(|_| i),
            _ => None,
        }
    }

    /// `after`: the entry that it goes on from.
    fn send(&mut self, request: String, claude: bool, after: Option<usize>, reference: String) -> Task<Message> {
        let i = self.add(None, request.clone());
        let mut old = 0;
        if let Some(e) = after.map(|k| &self.entries[k]) {
            let mut earlier = e.earlier.clone();
            earlier.push(thread::Earlier::of(e));
            old = e.id.unwrap_or(0);
            (self.entries[i].earlier, self.entries[i].follow) = (earlier, true);
        }
        (self.entries[i].claude, self.entries[i].reference) = (claude, reference.clone());
        let ask = self.call(move |a| async move { a.send(old, &request, claude, &reference).await }, move |r| Message::Asked(i, r));
        // A click on the button took the focus away.
        Task::batch([ask, self.go(Page::Request(i)), self.focus()])
    }

    fn save_mark(&mut self, i: usize) -> Task<Message> {
        let e = &self.entries[i];
        let (Some(id), rating, note) = (e.id, e.rating.clone(), e.note.clone()) else { return Task::none() };
        self.call(move |a| async move { a.rate(id, &rating, &note).await }, move |r| Message::Marked(i, r))
    }

    fn apply_look(&self) -> Task<Message> {
        let dark = match self.look.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.desktop_dark,
        };
        cosmic::command::set_theme(if dark { cosmic::Theme::dark() } else { light() })
    }

    fn on_service(&mut self, u: Update) -> Task<Message> {
        if let Some(id) = u.request() {
            match self.entries.iter_mut().find(|e| e.id == Some(id)) {
                Some(e) if e.end.is_none() && !matches!(u, Update::Queued(..)) => e.since = Instant::now(),
                Some(_) => {}
                // Ours, when an `Ask` is not answered yet; else of another program.
                None => {
                    if self.entries.iter().any(|e| e.id.is_none() && e.end.is_none()) || self.start.as_ref().is_some_and(|s| s.sending) {
                        self.early.push(u);
                    }
                    return Task::none();
                }
            }
        }
        match u {
            Update::Here(a, state, text, before) => {
                self.agent = Some(a);
                (self.state, self.state_text) = (state, text);
                if before.asking.iter().any(|a| a.1 == "secret") {
                    data::lock();
                }
                self.folders = before.folders;
                self.claude = before.claude;
                self.asked = before.questions;
                self.areas = before.areas;
                self.look = before.look;
                self.signer = before.signer;
                // The requests of a window that was closed go on here.
                let mut last = None;
                for (id, text, n) in before.requests {
                    let i = match self.entries.iter().position(|e| e.id == Some(id)) {
                        Some(i) => i,
                        None => self.add(Some(id), text),
                    };
                    let e = &mut self.entries[i];
                    e.undo |= e.request.starts_with("Undo: ");
                    e.before = (n > 0).then_some(n);
                    e.asks = before.asking.iter().find(|a| a.0 == id).map(|a| Card::new(a.1.clone(), a.2.clone()));
                    e.claude |= before.steps.iter().any(|s| s.0 == id && s.2 == "claude");
                    e.steps = before.steps.iter().filter(|s| s.0 == id).map(|(_, n, kind, text)| Step { n: *n, kind: kind.clone(), text: text.clone() }).collect();
                    last = Some(i);
                }
                let load = if self.state == "off" { self.load() } else { Task::none() };
                let show = match last {
                    Some(i) if self.page == Page::New => self.go(Page::Request(i)),
                    _ => Task::none(),
                };
                // The service is back: which of those that it lost can go on?
                let lost: Vec<_> = (0..self.entries.len()).filter(|i| self.entries[*i].end.as_ref().is_some_and(|e| e.0 == LOST)).map(|i| self.read_whole(i)).collect();
                Task::batch([Task::batch(lost), load, self.apply_look(), show, self.read_past(), self.read_flows(), self.call(|a| async move { a.lost().await }, |r| Message::Lost(r.unwrap_or_default()))])
            }
            Update::Gone(why) => {
                (self.state, self.state_text) = ("none".into(), why);
                self.early.clear();
                self.asked.clear();
                for e in self.entries.iter_mut().filter(|e| e.end.is_none()) {
                    e.finish(LOST, String::new());
                }
                Task::none()
            }
            Update::State(s, t) => {
                (self.state, self.state_text) = (s, t);
                Task::none()
            }
            Update::Step(id, n, kind, text) => {
                let Some(i) = self.entries.iter().position(|e| e.id == Some(id)) else { return Task::none() };
                let run = if kind == "thinking" { Task::none() } else { self.read_run(i) };
                let e = &mut self.entries[i];
                // Thinking grows; the newest text replaces the older one.
                let known = e.steps.iter().any(|s| s.n == n && s.kind == kind && s.text == text);
                match e.steps.iter_mut().find(|s| s.n == n && s.kind == kind && kind == "thinking") {
                    Some(s) => s.text = text,
                    // A window that opened meanwhile may have read this step already.
                    None if known => {}
                    None => e.steps.push(Step { n, kind, text }),
                }
                // The timeline stays where the user reads it.
                if self.shown().is_some_and(|e| e.id == Some(id) && e.end.is_none() && !e.process) { self.to_end() } else { run }
            }
            Update::Queued(id, n) => {
                if let Some(e) = self.entry(id).filter(|e| e.end.is_none()) {
                    // The time shown is the work, not the wait.
                    if n == 0 && e.steps.is_empty() {
                        (e.started, e.since) = (Instant::now(), Instant::now());
                    }
                    e.before = (n > 0).then_some(n);
                }
                Task::none()
            }
            Update::Asks((id, kind, questions)) => {
                if kind == "secret" {
                    data::lock();
                }
                let Some(i) = self.entries.iter().position(|e| e.id == Some(id) && e.end.is_none()) else { return Task::none() };
                let e = &mut self.entries[i];
                (e.asks, e.problem, e.pausing) = (Some(Card::new(kind, questions)), None, false);
                // Its card says whether a page is open.
                let run = if e.asks.as_ref().is_some_and(Card::held) { self.load_run(i) } else { Task::none() };
                if self.page == Page::Request(i) { Task::batch([run, if self.entries[i].process { self.to_start() } else { self.to_end() }]) } else { run }
            }
            Update::Approval(id, state, text) => {
                match self.asked.iter_mut().find(|a| a.0 == id) {
                    Some(a) => (a.1, a.2) = (state, text),
                    None => self.asked.push((id, state, text)),
                }
                self.asked.retain(|a| a.1 != "answered");
                if self.page == Page::Changes { self.read_changes() } else { Task::none() }
            }
            Update::Finished(id, kind, text) => {
                let i = self.entries.iter().position(|e| e.id == Some(id));
                if let Some(i) = i {
                    self.entries[i].finish(&kind, text);
                }
                let whole = i.map_or(Task::none(), |i| Task::batch([self.read_whole(i), self.read_run(i)]));
                // The answer is read from its start.
                let top = if i.is_some_and(|i| self.page == Page::Request(i)) { self.to_start() } else { Task::none() };
                Task::batch([whole, top, self.read_past(), match self.page {
                    Page::Changes => self.read_changes(),
                    Page::Runs => self.read_runs(),
                    // Its last run, and how many finished.
                    Page::Workflows | Page::New => self.read_flows(),
                    _ => Task::none(),
                }])
            }
        }
    }

    /// One line above the request box, when there is something to say that no request says already.
    fn view_state(&self) -> Option<Element<'_, Message>> {
        let s = theme::spacing();
        let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center);
        let line = |t: String| text::caption(t).width(Length::Fill);
        let retry = |label| button::text(label).on_press(Message::Load);
        Some(
            match self.state.as_str() {
                "" => row.push(line("Connecting".into())),
                "none" => row.push(line(format!("The AgentOS service is not running. {}", self.state_text))).push_maybe(self.agent.is_some().then(|| retry("Start it"))),
                // The request that is shown says it already, with its own button.
                "failed" if self.shown().is_some_and(|e| e.end.as_ref().is_some_and(|(k, why)| k == "error" && why.contains(&self.state_text))) => return None,
                "failed" => row.push(line(format!("The model is not running. {}", self.state_text))).push(retry("Try again")),
                // A request that runs says it itself.
                _ if self.unfinished() => return None,
                "waiting" => row.push(line(format!("The model cannot start yet. {} Your request waits until then.", self.state_text))),
                _ => return None,
            }
            .into(),
        )
    }

    /// The request box. One button of a view is highlighted: not this one while a question is open.
    fn view_box(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let can = !self.input.trim().is_empty() && self.agent.is_some();
        let input = text_input(if self.goes_on().is_some() { "What next?" } else { "Type a request" }, &self.input).id(self.input_id.clone()).on_input(Message::Input).on_submit(|_| Message::Send).width(Length::Fill);
        let quiet = self.shown().is_some_and(|e| self.needs_user(e) || !e.stopped.is_empty() || e.keep.is_some());
        let ask = if quiet { button::standard("Ask") } else { button::suggested("Ask") }.on_press_maybe(can.then_some(Message::Send));
        // One click = the yes to send this request to Anthropic.
        let claude = self.claude.then(|| {
            let b = button::standard("Ask Claude").on_press_maybe(can.then_some(Message::AskClaude));
            if can { claude_button(b) } else { b.into() }
        });
        let row = |n| widget::row::with_capacity(n).spacing(s.space_xs).align_y(Alignment::Center);
        let c = widget::column::with_capacity(6).spacing(s.space_xs).max_width(WIDTH).push_maybe(self.view_state());
        // The input stands in a row both times: else it loses the focus when the width changes.
        let request = matches!(self.page, Page::Request(_));
        let goes_on = self.goes_on().is_some();
        let c = c.push_maybe(request.then(|| self.view_goes_on(goes_on)));
        let reference = (self.references.0.len() > 1).then(|| self.view_reference());
        let sends = (self.claude && goes_on).then(|| crate::process::word("Ask Claude sends to Anthropic: your words in this request, the chosen workflow, and Claude's earlier answers. An answer of the local model is shown to you first."));
        let c = if self.core.is_condensed() {
            c.push(row(1).push(input)).push_maybe(reference).push(row(2).push(ask).push_maybe(claude))
        } else if let Some(reference) = reference {
            c.push(row(1).push(input)).push(row(3).push(widget::container(reference).width(Length::Fill)).push(ask).push_maybe(claude))
        } else {
            c.push(row(3).push(input).push(ask).push_maybe(claude))
        };
        c.push_maybe(sends).into()
    }

    /// Something needs the user, and neither the page nor the sidebar shows it.
    fn view_hint(&self) -> Option<Element<'_, Message>> {
        if self.core.nav_bar_active() {
            return None;
        }
        let mut l = self.entries.iter().enumerate().filter(|(i, e)| self.needs_user(e) && self.page != Page::Request(*i));
        let (i, _) = l.next()?;
        let n = 1 + l.count();
        let s = theme::spacing();
        let row = widget::row::with_capacity(2).align_y(Alignment::Center).push(text::body(format!("{n} question{} for you", if n == 1 { "" } else { "s" })).width(Length::Fill)).push(button::standard("Show").on_press(Message::Show(i)));
        Some(widget::container(row).padding([s.space_xxs, s.space_s]).width(Length::Fill).max_width(WIDTH).class(crate::process::surface(None)).into())
    }
}

fn claude_button<'a>(b: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    claude_too(b, "")
}

/// The same, when more than the request goes there.
fn claude_too<'a>(b: impl Into<Element<'a, Message>>, more: &'static str) -> Element<'a, Message> {
    widget::tooltip(b, text::body(format!("{TO_CLAUDE}{more}")), widget::tooltip::Position::Top).into()
}

fn short(t: &str, n: usize) -> String {
    let t = t.lines().next().unwrap_or("");
    if t.chars().count() > n { t.chars().take(n - 1).chain(['…']).collect() } else { t.into() }
}

/// Keys that no text field took.
fn key(e: Event, status: event::Status, _: window::Id) -> Option<Message> {
    let Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Character(c), modifiers, .. }) = e else {
        // The request box can take the focus only when the window is there.
        return matches!(e, Event::Window(window::Event::Opened { .. })).then_some(Message::Opened);
    };
    match c.as_str() {
        "n" if modifiers.control() => Some(Message::New),
        n @ ("1" | "2" | "3" | "4") if status == event::Status::Ignored && modifiers.is_empty() => n.parse().ok().map(|n: usize| Message::Choice(n - 1)),
        _ => None,
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = "org.agentos.Window";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, _: Flags) -> (Self, Task<Message>) {
        let mut app = App {
            core,
            agent: None,
            state: String::new(),
            state_text: String::new(),
            page: Page::New,
            input: String::new(),
            input_id: Id::unique(),
            list_id: Id::unique(),
            note_id: Id::unique(),
            entries: Vec::new(),
            past: Vec::new(),
            older: false,
            early: Vec::new(),
            asked: Vec::new(),
            folders: Default::default(),
            folders_problem: String::new(),
            areas: Vec::new(),
            look: LOOKS[0].into(),
            look_problem: String::new(),
            signer: String::new(),
            signer_note: String::new(),
            desktop_dark: false,
            history: Vec::new(),
            history_problem: String::new(),
            claude: false,
            workflows: Vec::new(),
            kind: "",
            workflows_problem: String::new(),
            sites: Vec::new(),
            runs_of: Default::default(),
            runs: None,
            runs_problem: String::new(),
            edit: None,
            edit_problem: String::new(),
            start: None,
            start_problem: String::new(),
            data: Default::default(),
            references: (vec!["None".into()], vec![String::new()]),
            reference: String::new(),
        };
        app.set_header_title("AgentOS".into());
        let title = match app.core.main_window_id() {
            Some(w) => app.set_window_title("AgentOS".into(), w),
            None => Task::none(),
        };
        (app, title)
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut s = vec![service::updates().map(Message::Service), service::desktop_dark().map(Message::Desktop), event::listen_with(key)];
        if self.unfinished() {
            s.push(cosmic::iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick));
        }
        Subscription::batch(s)
    }

    /// The menu button of libcosmic has an icon that only the COSMIC desktop has, so it is ours.
    fn nav_bar_enabled(&self) -> bool {
        false
    }

    fn header_start(&self) -> Vec<Element<'_, Message>> {
        let name = if self.core.nav_bar_active() { "Hide the sidebar" } else { "Show the sidebar" };
        vec![button::icon(widget::icon::from_name("sidebar-show-symbolic")).name(name).on_press(Message::Sidebar).into()]
    }

    fn nav_bar(&self) -> Element<'_, cosmic::Action<Message>> {
        self.view_sidebar().map(cosmic::Action::App)
    }

    /// Escape stops the request that is shown.
    fn on_escape(&mut self) -> Task<Message> {
        match self.shown() {
            Some(Entry { id: Some(id), end: None, .. }) => {
                let id = *id;
                self.update(Message::Stop(id))
            }
            _ => Task::none(),
        }
    }

    /// The shortcut was pressed while the window is open: bring it to the front.
    fn dbus_activation(&mut self, _: dbus_activation::Message) -> Task<Message> {
        let front = match self.core.main_window_id() {
            Some(w) => window::gain_focus(w),
            None => Task::none(),
        };
        let load = if self.state == "off" { self.load() } else { Task::none() };
        Task::batch([front, self.focus(), load])
    }

    fn update(&mut self, m: Message) -> Task<Message> {
        match m {
            Message::Go(p) => return self.go(p),
            Message::New => return Task::batch([self.go(Page::New), self.focus()]),
            Message::Example(t) => {
                self.input = t.into();
                return self.focus();
            }
            Message::Show(i) => return self.go(Page::Request(i)),
            Message::Open(id) => {
                let i = match self.entries.iter().position(|e| e.id == Some(id)) {
                    Some(i) => i,
                    None => {
                        let Some((_, _, text, kind, claude)) = self.past.iter().find(|p| p.0 == id).cloned() else { return Task::none() };
                        let i = self.add(Some(id), text);
                        self.entries[i].claude = claude;
                        self.entries[i].end = Some((kind, String::new()));
                        i
                    }
                };
                return self.go(Page::Request(i));
            }
            Message::Whole(i, r) => match r {
                Ok((past, rest)) => {
                    self.entries[i].fill(past, rest);
                    // Its run says whether there is something to remember.
                    if self.entries[i].told() {
                        return self.load_run(i);
                    }
                }
                Err(why) => self.entries[i].problem = Some(format!("The steps cannot be read: {why}")),
            },
            Message::Thread(i, Ok((turns, reference))) => {
                thread::put(&mut self.entries[i], turns, reference);
                if self.page == Page::Request(i) {
                    self.reference = self.entries[i].reference.clone();
                }
            }
            Message::Thread(i, Err(why)) => self.entries[i].problem = Some(format!("The earlier turns cannot be read: {why}")),
            Message::Reference(k) => self.reference = self.references.1.get(k).cloned().unwrap_or_default(),
            Message::Refer(name) => {
                let go = self.go(Page::New);
                self.reference = name;
                return Task::batch([go, self.focus()]);
            }
            Message::EarlierSteps(i, k) => {
                if let Some(t) = self.entries[i].earlier.get_mut(k) {
                    t.show = !t.show;
                }
            }
            Message::Delete(i, false) => self.entries[i].deleting = true,
            Message::Keep2(i) => self.entries[i].deleting = false,
            Message::Delete(i, true) => {
                let Some(id) = self.entries[i].id else { return Task::none() };
                self.entries[i].deleting = false;
                return self.call(move |a| async move { a.delete(id).await }, move |r| Message::Deleted(i, r));
            }
            Message::Deleted(i, Err(why)) => self.entries[i].problem = Some(format!("It was not deleted: {why}")),
            Message::Deleted(_, Ok(ids)) => {
                // The entries keep their places, but nothing of them stays.
                for e in self.entries.iter_mut().filter(|e| e.id.is_some_and(|id| ids.contains(&id))) {
                    *e = Entry::new(None, String::new());
                    e.finish("cancelled", String::new());
                }
                self.past.retain(|p| !ids.contains(&p.0));
                return Task::batch([self.go(Page::New), self.read_past(), self.focus()]);
            }
            Message::SaveWay(i, how) => {
                self.entries[i].offered = true;
                let (Some(id), Some(version)) = (self.entries[i].id, how) else { return Task::none() };
                return self.call(move |a| async move { a.save_way(id, version).await }, move |r| Message::WaySaved(i, r));
            }
            Message::WaySaved(i, r) => self.entries[i].problem = r.err().map(|why| format!("It was not saved: {why}")),
            Message::Past(Ok(list)) => {
                // Older ones that were read before stay.
                match list.last().and_then(|l| self.past.iter().position(|p| p.0 == l.0)) {
                    Some(i) => self.past.splice(..=i, list).for_each(drop),
                    None => (self.older, self.past) = (list.len() == PAST as usize, list),
                }
            }
            Message::Older => {
                let last = self.past.last().map_or(0, |p| p.0);
                return self.call(move |a| async move { a.requests(PAST * 4, last).await }, Message::MorePast);
            }
            Message::MorePast(Ok(list)) => {
                self.older = list.len() == PAST as usize * 4;
                self.past.extend(list);
            }
            Message::Past(Err(why)) | Message::MorePast(Err(why)) => eprintln!("past requests: {why}"),
            Message::Input(t) => {
                self.input = t;
                if self.state == "off" {
                    self.state = "loading".into();
                    return self.load();
                }
            }
            Message::Send | Message::AskClaude => {
                let request = self.input.trim().to_string();
                if request.is_empty() || self.agent.is_none() {
                    return Task::none();
                }
                self.input.clear();
                let after = self.goes_on();
                return self.send(request, matches!(m, Message::AskClaude), after, self.reference.clone());
            }
            Message::Again(i, claude) => {
                let (request, reference) = (self.entries[i].request.clone(), self.entries[i].reference.clone());
                // In a thread, or with a workflow as a help, it is sent again the same way.
                if self.entries[i].id.is_some() && (self.entries[i].follow || !reference.is_empty()) {
                    let after = self.entries[i].follow.then_some(i);
                    return self.send(request, claude, after, reference);
                }
                // One that was started with the button of a workflow uses that again.
                let Some(id) = self.entries[i].id else { return self.send(request, claude, None, reference) };
                let n = self.add(None, request);
                self.entries[n].claude = claude;
                let ask = self.call(move |a| async move { a.again(id, claude).await }, move |r| Message::Asked(n, r));
                return Task::batch([ask, self.go(Page::Request(n)), self.focus()]);
            }
            Message::Tell(i, a) => self.entries[i].tell.perform(a),
            Message::Next => return cosmic::iced::widget::operation::focus_next(),
            Message::Fix(i, how) => {
                let e = &mut self.entries[i];
                let Some(id) = e.id.filter(|_| e.asks.as_ref().is_some_and(Card::held)) else { return Task::none() };
                // The card goes at once, so that a second click does nothing. The text stays until the service has it.
                (e.fixing, e.problem) = (e.asks.take(), None);
                let text = if how == fix::How::Told { e.tell.text().trim().to_string() } else { String::new() };
                return self.call(move |a| async move { a.fix(id, how.word(), &text).await }, move |r| Message::Fixed(i, how, r));
            }
            Message::Fixed(i, how, r) => {
                let e = &mut self.entries[i];
                let card = e.fixing.take();
                match r {
                    Ok(()) if how == fix::How::Told => e.tell = Default::default(),
                    Ok(()) => {}
                    Err(why) => {
                        if e.end.is_none() && e.asks.is_none() {
                            e.asks = card;
                        }
                        e.problem = Some(format!("It did not go on: {why}"));
                    }
                }
            }
            Message::Pause(i) => {
                let Some(id) = self.entries[i].id else { return Task::none() };
                self.entries[i].pausing = true;
                return self.call(move |a| async move { a.pause(id).await }, move |r| Message::Paused(i, r));
            }
            // It works on a step still: the card comes when that is over.
            Message::Paused(_, Ok(true)) => {}
            Message::Paused(i, _) => self.entries[i].pausing = false,
            Message::Rem(i, m) => return self.on_rem(i, m),
            Message::Stopped(i, r) => self.entries[i].stopped = r.unwrap_or_default(),
            Message::Continue(old) => {
                let (Some(id), claude) = (self.entries[old].id, self.entries[old].claude) else { return Task::none() };
                // Once only.
                self.entries[old].stopped.clear();
                let i = self.add(None, self.entries[old].request.clone());
                let mut earlier = self.entries[old].earlier.clone();
                earlier.push(thread::Earlier::of(&self.entries[old]));
                (self.entries[i].claude, self.entries[i].earlier, self.entries[i].reference) = (claude, earlier, self.entries[old].reference.clone());
                // The text stays in the old one too, for when this fails.
                let text = self.entries[old].tell.text().trim().to_string();
                let ask = self.call(move |a| async move { if text.is_empty() { a.go_on(id).await } else { a.go_on_with(id, &text).await } }, move |r| Message::Asked(i, r));
                return Task::batch([ask, self.go(Page::Request(i))]);
            }
            Message::Asked(i, r) => {
                match r {
                    Ok(id) => self.entries[i].id = Some(id),
                    Err(why) => self.entries[i].finish("error", why),
                }
                let early = std::mem::take(&mut self.early);
                return Task::batch(early.into_iter().map(|u| self.on_service(u)).collect::<Vec<_>>());
            }
            Message::Stop(id) => {
                let stop = self.call(move |a| async move { a.cancel(id).await }, |_| Message::Nothing);
                return Task::batch([stop, self.focus()]);
            }
            Message::ShowQuestion(id) => {
                use cosmic::iced::platform_specific::shell::wayland::commands::activation::request_token;
                let Some(w) = self.core.main_window_id() else { return self.update(Message::Token(id, None)) };
                return request_token(Some("org.agentos.Question".into()), Some(w)).map(move |t| cosmic::Action::App(Message::Token(id, t)));
            }
            Message::Token(id, t) => return self.call(move |a| async move { a.show_question_of(id, &t.unwrap_or_default()).await }, |_| Message::Nothing),
            Message::Data(s) => return self.on_data(s),
            Message::Edit(s) => return self.on_edit(s),
            Message::Start(s) => return self.on_start(s),
            Message::Rows(Ok(rows)) => (self.history, self.history_problem) = (rows, String::new()),
            Message::Rows(Err(e)) => self.history_problem = e,
            Message::Folders(Ok(f)) => (self.folders, self.folders_problem) = (f, String::new()),
            Message::Folders(Err(e)) => self.folders_problem = e,
            Message::RemoveFolder(f, change) => {
                return self.call(
                    move |a| async move {
                        a.remove_folder(&f, change).await?;
                        a.folders().await
                    },
                    Message::Folders,
                );
            }
            Message::Saved(r) => match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                Ok(list) => {
                    let mut list: Vec<flows::Flow> = list;
                    self.references = thread::choices(&list);
                    // The last used one stands first.
                    list.sort_by_key(|f| std::cmp::Reverse(f.last));
                    (self.workflows, self.workflows_problem) = (list, String::new());
                }
                Err(why) => self.workflows_problem = why,
            },
            Message::Kind(k) => self.kind = k,
            Message::Sites(Ok(list)) => self.sites = list,
            Message::Sites(Err(e)) => self.workflows_problem = e,
            Message::ForgetSite(host) => {
                return self.call(
                    |a| async move {
                        a.forget_site(&host).await?;
                        a.sites().await
                    },
                    Message::Sites,
                );
            }
            Message::Forget(name) => {
                return self.workflow(move |a| async move { a.forget_workflow(&name).await });
            }
            Message::State(name, state) => return self.workflow(move |a| async move { a.set_workflow(&name, state).await }),
            Message::Improve(request) => return self.send(request, true, None, String::new()),
            Message::Undo(change) => {
                let what = self.history.iter().chain(self.entries.iter().flat_map(|e| &e.changes)).find(|r| r.0 == change).map(|r| r.5.clone()).unwrap_or_default();
                let i = self.add(None, format!("Undo: {what}"));
                self.entries[i].undo = true;
                let undo = self.call(move |a| async move { a.undo(change).await }, move |r| Message::Asked(i, r));
                return Task::batch([undo, self.go(Page::Request(i))]);
            }
            Message::Look(i) => {
                self.look = LOOKS[i.min(2)].into();
                let look = self.look.clone();
                return Task::batch([self.apply_look(), self.call(move |a| async move { a.set_look(&look).await }, Message::LookSaved)]);
            }
            Message::LookSaved(r) => self.look_problem = r.err().map_or(String::new(), |e| format!("The look was not saved: {e}")),
            Message::Signer(t) => (self.signer, self.signer_note) = (t, String::new()),
            Message::SaveSigner => {
                let name = self.signer.trim().to_string();
                return self.call(move |a| async move { a.set_signer(&name).await }, Message::SignerSaved);
            }
            Message::SignerSaved(r) => self.signer_note = r.err().map_or("Saved.".into(), |e| format!("The name was not saved: {e}")),
            Message::Desktop(dark) => {
                self.desktop_dark = dark;
                return self.apply_look();
            }
            Message::Opened => return self.focus(),
            Message::Sidebar => self.core.nav_bar_toggle(),
            Message::Load => return self.load(),
            Message::Lost(list) => {
                // The newest one is shown; the others stand in the sidebar.
                if let (Some((id, _)), Page::New) = (list.last(), self.page) {
                    let id = *id;
                    if self.entry(id).is_none() {
                        let i = self.add(Some(id), list.last().map(|l| l.1.clone()).unwrap_or_default());
                        self.entries[i].end = Some((LOST.into(), String::new()));
                        return self.go(Page::Request(i));
                    }
                }
            }
            Message::Reply(i, k, t) => {
                if let Some(q) = self.question(i, k) {
                    q.reply = t;
                }
            }
            Message::Keep(i, k, always) => {
                if let Some(q) = self.question(i, k) {
                    q.always = always;
                }
            }
            Message::Pick(i, k, t) => {
                let Some(q) = self.question(i, k) else { return Task::none() };
                (q.picked, q.reply) = (Some(t), String::new());
                // The only question: the click is the answer.
                if self.entries[i].asks.as_ref().is_some_and(|c| c.questions.len() == 1) {
                    return self.update(Message::Answer(i));
                }
            }
            Message::Choice(n) => {
                let Page::Request(i) = self.page else { return Task::none() };
                // Of several questions, the first without an answer.
                let Some(c) = self.entries[i].asks.as_ref().filter(|c| c.kind != "secret" && !c.held()) else { return Task::none() };
                let k = c.questions.iter().position(|q| q.picked.is_none() && q.reply.trim().is_empty()).unwrap_or(0);
                let Some(o) = c.questions.get(k).and_then(|q| q.options.get(n)).cloned() else { return Task::none() };
                return self.update(Message::Pick(i, k, o));
            }
            Message::Answer(i) => {
                let e = &self.entries[i];
                let (Some(id), Some(answers)) = (e.id, e.asks.as_ref().and_then(Card::answers)) else { return Task::none() };
                return self.call(move |a| async move { a.answer(id, answers).await }, move |r| Message::Answered(i, r));
            }
            Message::Answered(i, r) => {
                let e = &mut self.entries[i];
                match r {
                    Ok(()) => (e.asks, e.problem) = (None, None),
                    Err(why) => e.problem = Some(format!("The answer was not sent: {why}")),
                }
                return self.focus();
            }
            Message::Steps(i) => {
                self.entries[i].show_steps ^= true;
                return self.focus();
            }
            Message::Tab(i, process) => {
                self.entries[i].process = process;
                // The numbers and what waits for the user stand at the top there.
                let top = if process { self.to_start() } else { Task::none() };
                return Task::batch([self.read_run(i), top]);
            }
            Message::Run(i, r) => match r.and_then(|t| process::Run::read(&t)) {
                Ok(run) => {
                    (self.entries[i].run, self.entries[i].run_problem) = (Some(run), String::new());
                    return self.offer(i);
                }
                Err(why) => self.entries[i].run_problem = why,
            },
            Message::Part(i, k) => {
                let e = &mut self.entries[i];
                if !e.parts.remove(&k) {
                    e.parts.insert(k);
                }
            }
            Message::Runs(name, title) => {
                (self.runs_of, self.runs, self.runs_problem) = ((name, title), None, String::new());
                return self.go(Page::Runs);
            }
            Message::History(r) => match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                Ok(h) => (self.runs, self.runs_problem) = (Some(h), String::new()),
                Err(why) => self.runs_problem = why,
            },
            Message::OpenRun(id, request, kind, claude) => {
                let i = match self.entries.iter().position(|e| e.id == Some(id)) {
                    Some(i) => i,
                    None => {
                        let i = self.add(Some(id), request);
                        self.entries[i].claude = claude;
                        self.entries[i].end = Some((kind, String::new()));
                        i
                    }
                };
                self.entries[i].process = true;
                return self.go(Page::Request(i));
            }
            Message::ShowAll(i) => self.entries[i].show_all = true,
            Message::Mark(i, rating) => {
                let e = &mut self.entries[i];
                e.rating = rating.into();
                e.note_open = rating == "wrong";
                let focus = if rating == "wrong" { self.note_id.clone() } else { self.input_id.clone() };
                return Task::batch([self.save_mark(i), text_input::focus(focus)]);
            }
            Message::Note(i, t) => self.entries[i].note = t,
            Message::SaveNote(i) => {
                self.entries[i].note_open = false;
                return Task::batch([self.save_mark(i), self.focus()]);
            }
            Message::Marked(i, r) => {
                self.entries[i].problem = match r {
                    // It may have paused a workflow.
                    Ok(true) => {
                        self.entries[i].problem = None;
                        return self.read_whole(i);
                    }
                    Ok(false) => Some("The mark was not saved.".into()),
                    Err(e) => Some(format!("The mark was not saved: {e}")),
                }
            }
            Message::Service(u) => return self.on_service(u),
            Message::Tick | Message::Nothing => {}
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        if self.core.is_condensed() && self.core.nav_bar_active() {
            return widget::space().into();
        }
        let s = theme::spacing();
        let page = match self.page {
            Page::New => self.view_new(),
            Page::Request(i) => self.view_request(i, &self.entries[i]),
            Page::Workflows => self.view_workflows(),
            Page::Runs => self.view_runs(),
            Page::Edit => self.view_edit(),
            Page::Start => self.view_start(),
            Page::Changes => self.view_changes(&self.history),
            Page::Data => self.view_data(),
            Page::Settings => self.view_settings(),
        };
        let page = widget::scrollable(widget::container(widget::container(page).width(Length::Fill).max_width(if self.page == Page::New { HOME } else { WIDTH })).padding(s.space_m).center_x(Length::Fill)).id(self.list_id.clone()).height(Length::Fill);
        let hint = self.view_hint().map(|h| widget::container(h).padding([s.space_xs, s.space_m, 0, s.space_m]).center_x(Length::Fill));
        let ask = matches!(self.page, Page::Request(_)).then(|| widget::container(self.view_box()).padding(s.space_m).center_x(Length::Fill));
        let foot = match self.page {
            Page::Edit => self.view_edit_box(),
            Page::Start => self.view_start_box(),
            _ => None,
        };
        let ask = ask.or_else(|| foot.map(|b| widget::container(b).padding(s.space_m).center_x(Length::Fill)));
        // The parts keep their places, so that the request box keeps the focus.
        let hint = hint.map_or_else(|| widget::space().into(), Element::from);
        widget::column::with_capacity(3).push(hint).push(page).push_maybe(ask).into()
    }
}
