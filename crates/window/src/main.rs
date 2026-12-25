//! agentos: the window (D62). Type a request, watch the steps, get the answer, stop it, mark it.
//! It only talks to agentos-agentd over D-Bus and never runs an action itself.

mod service;

use std::time::{Duration, Instant};

use cosmic::app::{Core, CosmicFlags, Settings, Task};
use cosmic::iced::{Alignment, Event, Length, Size, Subscription, window};
use cosmic::prelude::*;
use cosmic::widget::{self, Id, button, selectable_text, text, text_input};
use cosmic::{dbus_activation, executor, theme};

use service::{AgentProxy, Update};

/// How an entry ended that the service did not finish.
const LOST: &str = "interrupted";
/// Kinds of steps that stand under the answer, not among the steps.
const AFTER: [&str; 2] = ["files", "workflow"];
/// Said before the click, because the click is the yes.
const TO_CLAUDE: &str = "Your request, and the web pages that Claude reads for it, go to Anthropic. Your files, mail and calendar do not.";
const ANSWER_TO_CLAUDE: &str = "Your answer goes to Anthropic.";
const WIDTH: f32 = 760.0;

fn main() -> cosmic::iced::Result {
    let settings = Settings::default().size(Size::new(820.0, 640.0)).default_icon_theme("Adwaita");
    cosmic::app::run_single_instance::<App>(settings, Flags)
}

#[derive(Clone, Debug)]
pub struct Flags;
impl CosmicFlags for Flags {
    type SubCommand = String;
    type Args = Vec<String>;
}

#[derive(Clone, Debug)]
pub enum Message {
    Input(String),
    Send,
    /// Claude does what stands in the text box, or the request of an entry again.
    AskClaude(Option<usize>),
    Asked(usize, Result<i64, String>),
    Stop,
    /// Takes a waiting request out of the queue.
    Drop(i64),
    Load,
    /// Requests that a stop of the service left undone.
    Lost(Vec<(i64, String)>),
    /// Sends such a request again.
    Again(usize),
    /// The text field of a question, and its answer; an empty one = "You decide".
    Reply(usize, String),
    Answer(usize, String),
    Answered(usize, Result<(), String>),
    Fold(usize),
    Mark(usize, &'static str),
    Note(usize, String),
    SaveNote(usize),
    Marked(usize, Result<bool, String>),
    Service(Update),
    /// Opens the window of a request's question: first a token for the focus, then the call.
    ShowQuestion(i64),
    Token(i64, Option<String>),
    /// Shows or hides the history.
    History,
    Rows(Result<Vec<service::Row>, String>),
    Undo(i64),
    /// Shows or hides the saved workflows.
    Workflows,
    Saved(Result<Vec<service::Saved>, String>),
    Forget(String),
    Opened,
    Tick,
    Nothing,
}

struct Step {
    n: u32,
    kind: String,
    text: String,
}

/// One request and what came of it.
struct Entry {
    /// Known when the service has answered `Ask`.
    id: Option<i64>,
    request: String,
    /// It undoes something, so it cannot be sent again.
    undo: bool,
    /// Claude does it.
    claude: bool,
    /// How many requests are before it; `None` = it runs or is over.
    before: Option<u32>,
    started: Instant,
    steps: Vec<Step>,
    /// Kind and text, when it is over.
    end: Option<(String, String)>,
    seconds: f32,
    folded: bool,
    rating: &'static str,
    note: String,
    note_open: bool,
    problem: Option<String>,
    /// The model asks the user: question and choices. The request waits.
    asks: Option<(String, Vec<String>)>,
    /// What stands in the field for the answer.
    reply: String,
}

impl Entry {
    fn new(id: Option<i64>, request: String, undo: bool) -> Entry {
        Entry { id, request, undo, claude: false, before: None, started: Instant::now(), steps: Vec::new(), end: None, seconds: 0.0, folded: false, rating: "", note: String::new(), note_open: false, problem: None, asks: None, reply: String::new() }
    }

    fn finish(&mut self, kind: &str, text: String) {
        self.seconds = self.started.elapsed().as_secs_f32();
        self.folded = true;
        self.before = None;
        self.asks = None;
        self.end = Some((kind.to_string(), text));
    }
}

pub struct App {
    core: Core,
    agent: Option<AgentProxy<'static>>,
    /// `none` while the service is away; else as the service says.
    state: String,
    state_text: String,
    input: String,
    input_id: Id,
    list_id: Id,
    note_id: Id,
    entries: Vec<Entry>,
    /// Signals that came before the answer to `Ask` said whose they are.
    early: Vec<Update>,
    /// The requests that wait for the user or for a file, also those of other programs.
    asked: Vec<service::Asked>,
    /// Folders that may be read, and that may be changed.
    folders: (Vec<String>, Vec<String>),
    /// The history, while it is shown.
    history: Option<Vec<service::Row>>,
    history_problem: String,
    /// The service can ask Claude.
    claude: bool,
    /// The saved workflows, while they are shown.
    workflows: Option<Vec<service::Saved>>,
    workflows_problem: String,
}

impl App {
    fn add(&mut self, id: Option<i64>, request: String, undo: bool) -> usize {
        self.entries.push(Entry::new(id, request, undo));
        self.entries.len() - 1
    }

    /// Reads the history again if it is shown.
    fn read_history(&self) -> Task<Message> {
        if self.history.is_none() {
            return Task::none();
        }
        self.call(|a| async move { a.history(100).await }, Message::Rows)
    }

    /// The entry that the model works on now, or else the first one that waits for the user.
    fn running(&self) -> Option<&Entry> {
        let mut l = self.entries.iter().filter(|e| e.end.is_none() && e.before.is_none());
        l.clone().find(|e| self.waits(e).is_none() && e.asks.is_none()).or_else(|| l.next())
    }

    /// Why an entry waits, if it stepped aside.
    fn waits(&self, e: &Entry) -> Option<&str> {
        self.asked.iter().find(|a| Some(a.0) == e.id).map(|a| a.1.as_str())
    }

    /// The question that has its turn: number, what is asked.
    fn next_question(&self) -> Option<(i64, &str)> {
        ["open", "closed", "waiting"].iter().find_map(|s| self.asked.iter().find(|a| a.1 == *s)).map(|a| (a.0, a.2.as_str()))
    }

    /// One of our requests runs or waits.
    fn unfinished(&self) -> bool {
        self.entries.iter().any(|e| e.end.is_none())
    }

    fn can_stop(&self) -> bool {
        self.running().is_some() || (self.state == "busy" && !self.unfinished())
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

    fn load(&self) -> Task<Message> {
        self.call(|a| async move { a.load().await }, |_| Message::Nothing)
    }

    fn to_end(&self) -> Task<Message> {
        cosmic::iced::widget::operation::snap_to_end(self.list_id.clone())
    }

    /// The entry a signal is about; `None` for the requests of other programs.
    fn entry(&mut self, id: i64) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.id == Some(id))
    }

    fn send(&mut self, request: String) -> Task<Message> {
        let i = self.add(None, request.clone(), false);
        let ask = self.call(move |a| async move { a.ask(&request).await }, move |r| Message::Asked(i, r));
        // A click on the button took the focus away.
        Task::batch([ask, self.to_end(), text_input::focus(self.input_id.clone())])
    }

    fn send_claude(&mut self, request: String) -> Task<Message> {
        let i = self.add(None, request.clone(), false);
        self.entries[i].claude = true;
        let ask = self.call(move |a| async move { a.ask_claude(&request).await }, move |r| Message::Asked(i, r));
        Task::batch([ask, self.to_end(), text_input::focus(self.input_id.clone())])
    }

    fn read_workflows(&self) -> Task<Message> {
        if self.workflows.is_none() {
            return Task::none();
        }
        self.call(|a| async move { a.workflows().await }, Message::Saved)
    }

    fn save_mark(&mut self, i: usize) -> Task<Message> {
        let e = &self.entries[i];
        let (Some(id), rating, note) = (e.id, e.rating, e.note.clone()) else { return Task::none() };
        self.call(move |a| async move { a.rate(id, rating, &note).await }, move |r| Message::Marked(i, r))
    }

    fn on_service(&mut self, u: Update) -> Task<Message> {
        if let Some(id) = u.request()
            && self.entry(id).is_none()
        {
            // Ours, when an `Ask` is not answered yet; else of another program.
            if self.entries.iter().any(|e| e.id.is_none() && e.end.is_none()) {
                self.early.push(u);
            }
            return Task::none();
        }
        match u {
            Update::Here(a, state, text, before) => {
                self.agent = Some(a);
                (self.state, self.state_text) = (state, text);
                self.folders = before.folders;
                self.claude = before.claude;
                self.asked = before.questions;
                // The requests of a window that was closed go on here.
                for (id, text, n) in before.requests {
                    let i = match self.entries.iter().position(|e| e.id == Some(id)) {
                        Some(i) => i,
                        None => self.add(Some(id), text, false),
                    };
                    self.entries[i].before = (n > 0).then_some(n);
                    self.entries[i].asks = before.asking.iter().find(|a| a.0 == id).map(|a| (a.1.clone(), a.2.clone()));
                    self.entries[i].claude |= before.steps.iter().any(|s| s.0 == id && s.2 == "claude");
                    self.entries[i].steps = before.steps.iter().filter(|s| s.0 == id).map(|(_, n, kind, text)| Step { n: *n, kind: kind.clone(), text: text.clone() }).collect();
                }
                let load = if self.state == "off" { self.load() } else { Task::none() };
                Task::batch([load, self.read_history(), self.to_end(), self.call(|a| async move { a.lost().await }, |r| Message::Lost(r.unwrap_or_default()))])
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
                let Some(e) = self.entry(id) else { return Task::none() };
                // Thinking grows; the newest text replaces the older one.
                let known = e.steps.iter().any(|s| s.n == n && s.kind == kind && s.text == text);
                match e.steps.iter_mut().find(|s| s.n == n && s.kind == kind && kind == "thinking") {
                    Some(s) => s.text = text,
                    // A window that opened meanwhile may have read this step already.
                    None if known => {}
                    None => e.steps.push(Step { n, kind, text }),
                }
                self.to_end()
            }
            Update::Queued(id, n) => {
                if let Some(e) = self.entry(id).filter(|e| e.end.is_none()) {
                    // The time shown is the work, not the wait.
                    if n == 0 && e.steps.is_empty() {
                        e.started = Instant::now();
                    }
                    e.before = (n > 0).then_some(n);
                }
                Task::none()
            }
            Update::Asks(id, question, options) => {
                if let Some(e) = self.entry(id).filter(|e| e.end.is_none()) {
                    (e.asks, e.reply, e.problem) = (Some((question, options)), String::new(), None);
                }
                self.to_end()
            }
            Update::Approval(id, state, text) => {
                match self.asked.iter_mut().find(|a| a.0 == id) {
                    Some(a) => (a.1, a.2) = (state, text),
                    None => self.asked.push((id, state, text)),
                }
                self.asked.retain(|a| a.1 != "answered");
                self.read_history()
            }
            Update::Finished(id, kind, text) => {
                if let Some(e) = self.entry(id) {
                    e.finish(&kind, text);
                }
                Task::batch([self.to_end(), self.read_history()])
            }
        }
    }

    fn view_entry<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(6).spacing(s.space_xs).push(text::heading(&e.request));
        if !e.folded {
            // The question that is open stands in its card.
            let open = e.asks.as_ref().and_then(|_| e.steps.iter().rposition(|s| s.kind == "question"));
            for (_, step) in e.steps.iter().enumerate().filter(|(k, s)| !AFTER.contains(&s.kind.as_str()) && Some(*k) != open) {
                c = c.push(match step.kind.as_str() {
                    "call" => widget::container(selectable_text(&step.text)).padding([0, 0, 0, s.space_s]),
                    "result" => widget::container(selectable_text(&step.text).size(12.0)).padding([0, 0, 0, s.space_l]),
                    "question" => widget::container(selectable_text(format!("I asked: {}", step.text))).padding([0, 0, 0, s.space_s]),
                    "answer" => widget::container(selectable_text(format!("You: {}", step.text))).padding([0, 0, 0, s.space_s]),
                    _ => widget::container(text::caption(&step.text)).padding([0, 0, 0, s.space_s]),
                });
            }
        }
        if let (None, Some(n)) = (&e.end, e.before) {
            let line = widget::row::with_capacity(2)
                .spacing(s.space_xs)
                .align_y(Alignment::Center)
                .push(text::caption(format!("Waiting, {n} before it")))
                .push_maybe(e.id.map(|id| button::text("Cancel").on_press(Message::Drop(id))));
            return c.push(line).into();
        }
        if let Some((question, options)) = &e.asks {
            return c.push(self.view_question(i, e, question, options)).into();
        }
        let Some((kind, answer)) = &e.end else {
            let waits = self.waits(e);
            let now = match self.state.as_str() {
                _ if waits == Some("locked") => "Waiting until another change to the same file is over",
                _ if waits == Some("waiting") => "Waiting for your answer, after the question that is open now",
                _ if waits == Some("open") => "Waiting for your answer in the question window",
                _ if waits.is_some() => "Waiting for your answer",
                _ if e.claude => "Claude is working",
                "loading" => "Loading the model",
                "waiting" | "failed" | "off" => "Waiting for the model",
                _ => "Working",
            };
            let line = widget::row::with_capacity(4)
                .spacing(s.space_xs)
                .align_y(Alignment::Center)
                .push(widget::progress_bar::indeterminate_circular().size(18.0))
                .push(text::caption(format!("{now}, {} s", e.started.elapsed().as_secs())))
                .push_maybe(e.id.filter(|_| matches!(waits, Some("closed" | "waiting"))).map(|id| button::text("Show question").on_press(Message::ShowQuestion(id))))
                .push_maybe(e.id.filter(|_| waits.is_some()).map(|id| button::text("Cancel").on_press(Message::Drop(id))));
            return c.push(line).into();
        };
        c = c.push(match kind.as_str() {
            "cancelled" => selectable_text("Stopped."),
            LOST => selectable_text("The AgentOS service stopped before this was done."),
            "error" => selectable_text(format!("This did not work: {answer}")),
            _ => selectable_text(answer),
        });
        // From the service, not from the model.
        if let Some(f) = e.steps.iter().find(|s| s.kind == "files" && !self.folders.1.is_empty()) {
            c = c.push(text::caption(&f.text));
        }
        if let Some(w) = e.steps.iter().rev().find(|s| s.kind == "workflow") {
            c = c.push(text::caption(&w.text));
        }
        let mut row = widget::row::with_capacity(5).spacing(s.space_xs).align_y(Alignment::Center);
        if kind == LOST && !e.undo {
            row = row.push(button::suggested("Send again").on_press(Message::Again(i)));
        } else if e.id.is_some() {
            for (name, value) in [("Good", "good"), ("Wrong", "wrong")] {
                let on = e.rating == value;
                let b = if on { button::suggested(name) } else { button::text(name) };
                row = row.push(b.on_press(Message::Mark(i, if on { "" } else { value })));
            }
        }
        if e.steps.iter().any(|s| !AFTER.contains(&s.kind.as_str())) {
            row = row.push(button::text(if e.folded { "Show steps" } else { "Hide steps" }).on_press(Message::Fold(i)));
        }
        // The local model did not manage: Claude shows how.
        if self.claude && !e.claude && !e.undo && ["reply", "suggest", "stopped", "error"].contains(&kind.as_str()) {
            row = row.push(claude_button(button::text("Let Claude do it").on_press(Message::AskClaude(Some(i)))));
        }
        c = c.push(row.push(text::caption(format!("{:.1} s", e.seconds))));
        if e.note_open {
            c = c.push(
                text_input("What should it have done? (optional, Enter saves)", &e.note).id(self.note_id.clone()).on_input(move |t| Message::Note(i, t)).on_submit(move |_| Message::SaveNote(i)),
            );
        } else if e.rating == "wrong" && !e.note.is_empty() {
            c = c.push(text::caption(format!("Your note: {}", e.note)));
        }
        if let Some(p) = &e.problem {
            c = c.push(text::caption(p));
        }
        c.into()
    }

    /// The card of a question. It has a field of its own; the request box always starts a new request.
    fn view_question<'a>(&'a self, i: usize, e: &'a Entry, question: &'a str, options: &'a [String]) -> Element<'a, Message> {
        let s = theme::spacing();
        let choice = |o: &'a String| button::standard(short(o, 60)).on_press(Message::Answer(i, o.clone())).into();
        let mut buttons: Vec<Element<'a, Message>> = options.iter().map(choice).collect();
        buttons.push(button::text("You decide").on_press(Message::Answer(i, String::new())).into());
        let reply = e.reply.trim();
        let field = text_input(if options.is_empty() { "Your answer" } else { "Another answer" }, &e.reply)
            .on_input(move |t| Message::Reply(i, t))
            .on_submit(move |t| if t.trim().is_empty() { Message::Nothing } else { Message::Answer(i, t.trim().to_string()) })
            .width(Length::Fill);
        let send = button::suggested("OK").on_press_maybe((!reply.is_empty()).then(|| Message::Answer(i, reply.to_string())));
        let card = widget::column::with_capacity(6)
            .spacing(s.space_s)
            .push(selectable_text(question))
            .push(widget::flex_row(buttons).row_spacing(s.space_xs).column_spacing(s.space_xs))
            .push(widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(field).push(send))
            .push_maybe(e.claude.then(|| text::caption(ANSWER_TO_CLAUDE)))
            .push_maybe(e.problem.as_ref().map(text::caption));
        let foot = widget::row::with_capacity(2)
            .spacing(s.space_xs)
            .align_y(Alignment::Center)
            .push(text::caption("This request waits for your answer."))
            .push_maybe(e.id.map(|id| button::text("Cancel").on_press(Message::Drop(id))));
        widget::column::with_capacity(2)
            .spacing(s.space_xs)
            .push(widget::container(card).padding(s.space_s).width(Length::Fill).class(theme::Container::Card))
            .push(foot)
            .into()
    }

    fn view_history<'a>(&'a self, rows: &'a [service::Row]) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(rows.len() + 2).spacing(s.space_m).push(text::title4("Changes"));
        if !self.history_problem.is_empty() {
            c = c.push(text::body(format!("The history cannot be read: {}", self.history_problem)));
        } else if rows.is_empty() {
            c = c.push(text::body("No file was changed yet."));
        }
        for (id, t, action, target, state, result, can_undo, request) in rows {
            let words = match state.as_str() {
                "done" => "Done",
                "undone" => "Done, then undone",
                "denied" => "You said no",
                "stopped" => "Stopped before an answer",
                "asked" => "Waits for your answer",
                "running" => "Running",
                "failed" => "Failed",
                "not answered" => "Not answered",
                _ => "Not sure if it was done",
            };
            let head = if state == "done" || state == "undone" { result.clone() } else { format!("{}: {target}", action_word(action)) };
            let mut about = widget::column::with_capacity(3).spacing(s.space_xxxs).width(Length::Fill).push(selectable_text(head)).push(text::caption(format!("{}. {words}.", ago(*t))));
            if ["failed", "not answered", "unknown"].contains(&state.as_str()) {
                about = about.push(text::caption(result));
            }
            if !request.starts_with("Undo: ") {
                about = about.push(text::caption(format!("Request: {request}")));
            }
            let row = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(about);
            c = c.push(row.push_maybe(can_undo.then(|| button::standard("Undo").on_press(Message::Undo(*id)))));
        }
        c.into()
    }

    fn view_workflows<'a>(&'a self, list: &'a [service::Saved]) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(list.len() + 2).spacing(s.space_m).push(text::title4("Workflows"));
        if !self.workflows_problem.is_empty() {
            c = c.push(text::body(format!("The workflows cannot be read: {}", self.workflows_problem)));
        } else if list.is_empty() {
            c = c.push(text::body("Nothing is saved yet. When Claude does a web lookup for you, it writes down how, and the local model can repeat it."));
        }
        for (name, title, when, steps, used, good, wrong) in list {
            let about = widget::column::with_capacity(4)
                .spacing(s.space_xxs)
                .width(Length::Fill)
                .push(text::heading(title))
                .push(text::caption(when))
                .push(selectable_text(steps).size(12.0))
                .push(text::caption(format!("Used {used} times by the local model. You marked {good} good and {wrong} wrong.")));
            let row = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(about);
            c = c.push(row.push(button::standard("Remove").on_press(Message::Forget(name.clone()))));
        }
        c.into()
    }

    fn view_state(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center);
        let retry = |label| button::text(label).on_press(Message::Load);
        if let Some((id, what)) = self.next_question() {
            let n = self.asked.iter().filter(|a| a.1 != "locked").count();
            let head = if n > 1 { format!("{n} questions wait for your answer. First: {what}") } else { format!("A question waits for your answer: {what}") };
            return row
                .push(text::caption(head).width(Length::Fill))
                .push(button::suggested("Show question").on_press(Message::ShowQuestion(id)))
                .into();
        }
        match self.state.as_str() {
            "ready" => row.push(text::caption("Ready")),
            "busy" => row.push(text::caption("Working")),
            "loading" => row.push(widget::progress_bar::indeterminate_circular().size(18.0)).push(text::caption("Loading the model. You can already type.")),
            "waiting" => row.push(text::caption(format!("{} Requests wait until then.", self.state_text)).width(Length::Fill)),
            "off" => row.push(text::caption("The model is not running. It starts when you type.")),
            "failed" => row.push(text::caption(format!("The model is not running. {}", self.state_text)).width(Length::Fill)).push(retry("Try again")),
            "none" => row
                .push(text::caption(format!("The AgentOS service is not running. {}", self.state_text)).width(Length::Fill))
                .push_maybe(self.agent.is_some().then(|| retry("Start it"))),
            _ => row.push(text::caption("Connecting")),
        }
        .into()
    }
}

fn claude_button<'a>(b: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    widget::tooltip(b, text::body(TO_CLAUDE), widget::tooltip::Position::Top).into()
}

fn short(t: &str, n: usize) -> String {
    if t.chars().count() > n { t.chars().take(n - 1).chain(['…']).collect() } else { t.into() }
}

fn action_word(action: &str) -> &str {
    match action {
        "files.create" => "Create",
        "files.write" => "Write",
        "files.edit" => "Edit",
        "files.move" => "Move",
        "files.copy" => "Copy",
        "files.compress" => "Pack",
        "files.extract" => "Unpack",
        "files.delete" => "Move to the trash",
        "undo.apply" => "Undo",
        "docs.create" => "Create a document",
        "docs.export" => "Export",
        "docs.edit" => "Edit a document",
        "docs.write" => "Add to a document",
        "docs.set" => "Change the look",
        "sheets.set" => "Change a cell",
        "web.find" => "Search the web",
        "web.open" => "Open a web page",
        "tabs.close" => "Close a web page",
        "page.click" => "Click in a web page",
        "page.type" => "Type into a web page",
        "email.create" => "Write an email draft",
        "email.send" => "Send a mail",
        "calendar.create" => "Add an event",
        "calendar.delete" => "Delete an event",
        a => a,
    }
}

/// How long ago, in words.
fn ago(t: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let (n, unit) = match (now - t).max(0) {
        0..60 => return "Just now".into(),
        s @ 60..3600 => (s / 60, "minute"),
        s @ 3600..86_400 => (s / 3600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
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
            input: String::new(),
            input_id: Id::unique(),
            list_id: Id::unique(),
            note_id: Id::unique(),
            entries: Vec::new(),
            early: Vec::new(),
            asked: Vec::new(),
            folders: Default::default(),
            history: None,
            history_problem: String::new(),
            claude: false,
            workflows: None,
            workflows_problem: String::new(),
        };
        app.set_header_title("AgentOS".into());
        let title = match app.core.main_window_id() {
            Some(w) => app.set_window_title("AgentOS".into(), w),
            None => Task::none(),
        };
        (app, title)
    }

    fn subscription(&self) -> Subscription<Message> {
        // The text box can take the focus only when the window is there.
        let opened = cosmic::iced::event::listen_with(|e, _, _| matches!(e, Event::Window(window::Event::Opened { .. })).then_some(Message::Opened));
        let mut s = vec![service::updates().map(Message::Service), opened];
        if self.unfinished() {
            s.push(cosmic::iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick));
        }
        Subscription::batch(s)
    }

    fn header_end(&self) -> Vec<Element<'_, Message>> {
        let w = button::text(if self.workflows.is_some() { "Back" } else { "Workflows" }).on_press_maybe(self.agent.is_some().then_some(Message::Workflows));
        vec![w.into(), button::text(if self.history.is_some() { "Back" } else { "History" }).on_press_maybe(self.agent.is_some().then_some(Message::History)).into()]
    }

    /// Escape stops the running request.
    fn on_escape(&mut self) -> Task<Message> {
        if self.can_stop() { self.update(Message::Stop) } else { Task::none() }
    }

    /// The shortcut was pressed while the window is open: bring it to the front.
    fn dbus_activation(&mut self, _: dbus_activation::Message) -> Task<Message> {
        let front = match self.core.main_window_id() {
            Some(w) => window::gain_focus(w),
            None => Task::none(),
        };
        let load = if self.state == "off" { self.load() } else { Task::none() };
        Task::batch([front, text_input::focus(self.input_id.clone()), load])
    }

    fn update(&mut self, m: Message) -> Task<Message> {
        match m {
            Message::Input(t) => {
                self.input = t;
                if self.state == "off" {
                    self.state = "loading".into();
                    return self.load();
                }
            }
            Message::Send => {
                let request = self.input.trim().to_string();
                if request.is_empty() || self.agent.is_none() {
                    return Task::none();
                }
                self.input.clear();
                (self.history, self.workflows) = (None, None);
                return self.send(request);
            }
            Message::AskClaude(from) => {
                let request = from.map_or(self.input.trim(), |i| &self.entries[i].request).to_string();
                if request.is_empty() || self.agent.is_none() {
                    return Task::none();
                }
                if from.is_none() {
                    self.input.clear();
                }
                (self.history, self.workflows) = (None, None);
                return self.send_claude(request);
            }
            Message::Workflows => {
                self.workflows = if self.workflows.is_some() { None } else { Some(Vec::new()) };
                self.history = None;
                return self.read_workflows();
            }
            Message::Saved(r) => match r {
                Ok(list) if self.workflows.is_some() => (self.workflows, self.workflows_problem) = (Some(list), String::new()),
                Ok(_) => {}
                Err(e) => self.workflows_problem = e,
            },
            Message::Forget(name) => {
                let gone = self.call(move |a| async move { a.forget_workflow(&name).await?; a.workflows().await }, Message::Saved);
                return gone;
            }
            Message::Asked(i, r) => {
                match r {
                    Ok(id) => self.entries[i].id = Some(id),
                    Err(why) => self.entries[i].finish("error", why),
                }
                let early = std::mem::take(&mut self.early);
                return Task::batch(early.into_iter().map(|u| self.on_service(u)).collect::<Vec<_>>());
            }
            Message::Drop(id) => return self.call(move |a| async move { a.cancel(id).await }, |_| Message::Nothing),
            Message::Stop => {
                // 0 = whatever runs: a request from before this window was opened.
                let id = match self.running() {
                    Some(Entry { id: Some(id), .. }) => *id,
                    None if self.can_stop() => 0,
                    _ => return Task::none(),
                };
                let stop = self.call(move |a| async move { a.cancel(id).await }, |_| Message::Nothing);
                return Task::batch([stop, text_input::focus(self.input_id.clone())]);
            }
            Message::ShowQuestion(id) => {
                use cosmic::iced::platform_specific::shell::wayland::commands::activation::request_token;
                let Some(w) = self.core.main_window_id() else { return self.update(Message::Token(id, None)) };
                return request_token(Some("org.agentos.Question".into()), Some(w)).map(move |t| cosmic::Action::App(Message::Token(id, t)));
            }
            Message::Token(id, t) => return self.call(move |a| async move { a.show_question_of(id, &t.unwrap_or_default()).await }, |_| Message::Nothing),
            Message::History => {
                self.history = if self.history.is_some() { None } else { Some(Vec::new()) };
                self.workflows = None;
                return self.read_history();
            }
            Message::Rows(r) => match r {
                Ok(rows) if self.history.is_some() => (self.history, self.history_problem) = (Some(rows), String::new()),
                Ok(_) => {}
                Err(e) => self.history_problem = e,
            },
            Message::Undo(change) => {
                let what = self.history.iter().flatten().find(|r| r.0 == change).map(|r| r.5.clone()).unwrap_or_default();
                self.history = None;
                let i = self.add(None, format!("Undo: {what}"), true);
                let undo = self.call(move |a| async move { a.undo(change).await }, move |r| Message::Asked(i, r));
                return Task::batch([undo, self.to_end()]);
            }
            Message::Opened => return text_input::focus(self.input_id.clone()),
            Message::Load => return self.load(),
            Message::Lost(list) => {
                for (id, request) in list {
                    // A window that stayed open has it already.
                    if self.entry(id).is_none() {
                        let i = self.add(Some(id), request, false);
                        self.entries[i].finish(LOST, String::new());
                    }
                }
            }
            Message::Again(i) => {
                if let Some((k, t)) = &mut self.entries[i].end {
                    (*k, *t) = ("error".into(), "the service stopped. It was sent again.".into());
                }
                let request = self.entries[i].request.clone();
                return if self.entries[i].claude { self.send_claude(request) } else { self.send(request) };
            }
            Message::Reply(i, t) => self.entries[i].reply = t,
            Message::Answer(i, t) => {
                let Some(id) = self.entries[i].id.filter(|_| self.entries[i].asks.is_some()) else { return Task::none() };
                return self.call(move |a| async move { a.answer(id, &t).await }, move |r| Message::Answered(i, r));
            }
            Message::Answered(i, r) => {
                let e = &mut self.entries[i];
                match r {
                    Ok(()) => (e.asks, e.reply, e.problem) = (None, String::new(), None),
                    Err(why) => e.problem = Some(format!("The answer was not sent: {why}")),
                }
                return text_input::focus(self.input_id.clone());
            }
            Message::Fold(i) => {
                self.entries[i].folded ^= true;
                return text_input::focus(self.input_id.clone());
            }
            Message::Mark(i, rating) => {
                let e = &mut self.entries[i];
                e.rating = rating;
                e.note_open = rating == "wrong";
                // One note box at a time.
                for (j, other) in self.entries.iter_mut().enumerate() {
                    other.note_open &= j == i;
                }
                let focus = if rating == "wrong" { self.note_id.clone() } else { self.input_id.clone() };
                return Task::batch([self.save_mark(i), text_input::focus(focus)]);
            }
            Message::Note(i, t) => self.entries[i].note = t,
            Message::SaveNote(i) => {
                self.entries[i].note_open = false;
                return Task::batch([self.save_mark(i), text_input::focus(self.input_id.clone())]);
            }
            Message::Marked(i, r) => {
                self.entries[i].problem = match r {
                    Ok(true) => None,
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
        let s = theme::spacing();
        let mut list = widget::column::with_capacity(self.entries.len() + 1).spacing(s.space_l).width(Length::Fill);
        if let Some(rows) = &self.history {
            list = list.push(self.view_history(rows));
        } else if let Some(saved) = &self.workflows {
            list = list.push(self.view_workflows(saved));
        } else if self.entries.is_empty() {
            list = list
                .push(text::title4("What do you want to know?"))
                .push(text::body(format!("I can search and read your files in {}, and look at the system and running programs.", self.folders.0.join(", "))))
                .push(text::body(match self.folders.1.as_slice() {
                    [] => "I cannot change files: no folder is allowed for it.".to_string(),
                    f => format!("I can change files only in {}. I ask you before every change, and you can undo it.", f.join(", ")),
                }))
                .push_maybe(self.claude.then(|| text::body(format!("\"Ask Claude\" is for web lookups that I cannot do yet. Claude does it here once and writes down how, and then I can repeat it. {TO_CLAUDE}"))));
        }
        for (i, e) in self.entries.iter().enumerate().filter(|_| self.history.is_none() && self.workflows.is_none()) {
            list = list.push(self.view_entry(i, e));
        }
        let list = widget::scrollable(widget::container(widget::container(list).max_width(WIDTH)).padding(s.space_m).center_x(Length::Fill)).id(self.list_id.clone()).height(Length::Fill);

        let input = text_input("Type a request", &self.input).id(self.input_id.clone()).on_input(Message::Input).on_submit(|_| Message::Send).width(Length::Fill);
        let ask = button::suggested("Ask").on_press_maybe((!self.input.trim().is_empty() && self.agent.is_some()).then_some(Message::Send));
        // One click = the yes to send this request to Anthropic.
        let claude = self.claude.then(|| claude_button(button::standard("Ask Claude").on_press_maybe((!self.input.trim().is_empty() && self.agent.is_some()).then_some(Message::AskClaude(None)))));
        let stop = self.can_stop().then(|| button::destructive("Stop").on_press(Message::Stop));
        let bar = widget::column::with_capacity(2)
            .spacing(s.space_xs)
            .max_width(WIDTH)
            .push(self.view_state())
            .push(widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(input).push(ask).push_maybe(claude).push_maybe(stop));
        widget::column::with_capacity(2).push(list).push(widget::container(bar).padding(s.space_m).center_x(Length::Fill)).into()
    }
}
