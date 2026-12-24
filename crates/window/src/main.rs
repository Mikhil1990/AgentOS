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
    Asked(usize, Result<i64, String>),
    Stop,
    /// Takes a waiting request out of the queue.
    Drop(i64),
    Load,
    /// Requests that a stop of the service left undone.
    Lost(Vec<(i64, String)>),
    /// Sends such a request again.
    Again(usize),
    NewTopic,
    Fold(usize),
    Mark(usize, &'static str),
    Note(usize, String),
    SaveNote(usize),
    Marked(usize, Result<bool, String>),
    Service(Update),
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
    /// It answers a question, so it makes no sense alone.
    answer: bool,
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
}

impl Entry {
    fn new(id: Option<i64>, request: String, answer: bool) -> Entry {
        Entry { id, request, answer, before: None, started: Instant::now(), steps: Vec::new(), end: None, seconds: 0.0, folded: false, rating: "", note: String::new(), note_open: false, problem: None }
    }

    fn finish(&mut self, kind: &str, text: String) {
        self.seconds = self.started.elapsed().as_secs_f32();
        self.folded = true;
        self.before = None;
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
}

impl App {
    /// The entry that runs now.
    fn running(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.end.is_none() && e.before.is_none())
    }

    /// One of our requests runs or waits.
    fn unfinished(&self) -> bool {
        self.entries.iter().any(|e| e.end.is_none())
    }

    /// The entry whose question the next request answers: the newest one, as in the service.
    fn question(&self) -> Option<usize> {
        self.entries.iter().rposition(|e| e.end.as_ref().is_some_and(|(k, _)| k == "ask"))
    }

    /// The open question is answered or dropped. The service keeps one per window, so all go.
    fn close_question(&mut self) {
        for (k, _) in self.entries.iter_mut().filter_map(|e| e.end.as_mut()) {
            if k == "ask" {
                *k = "reply".into();
            }
        }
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
        let answer = self.question().is_some();
        self.close_question();
        let i = self.entries.len();
        self.entries.push(Entry::new(None, request.clone(), answer));
        let ask = self.call(move |a| async move { a.ask(&request).await }, move |r| Message::Asked(i, r));
        // A click on the button took the focus away.
        Task::batch([ask, self.to_end(), text_input::focus(self.input_id.clone())])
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
            Update::Here(a, state, text) => {
                self.agent = Some(a);
                (self.state, self.state_text) = (state, text);
                let load = if self.state == "off" { self.load() } else { Task::none() };
                Task::batch([load, self.call(|a| async move { a.lost().await }, |r| Message::Lost(r.unwrap_or_default()))])
            }
            Update::Gone(why) => {
                (self.state, self.state_text) = ("none".into(), why);
                self.early.clear();
                self.close_question();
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
                match e.steps.iter_mut().find(|s| s.n == n && s.kind == kind && kind == "thinking") {
                    Some(s) => s.text = text,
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
            Update::Finished(id, kind, text) => {
                if let Some(e) = self.entry(id) {
                    e.finish(&kind, text);
                }
                self.to_end()
            }
        }
    }

    fn view_entry<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(6).spacing(s.space_xs).push(text::heading(&e.request));
        if !e.folded {
            for step in &e.steps {
                c = c.push(match step.kind.as_str() {
                    "call" => widget::container(selectable_text(&step.text)).padding([0, 0, 0, s.space_s]),
                    "result" => widget::container(selectable_text(&step.text).size(12.0)).padding([0, 0, 0, s.space_l]),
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
        let Some((kind, answer)) = &e.end else {
            let now = match self.state.as_str() {
                "loading" => "Loading the model",
                "waiting" | "failed" | "off" => "Waiting for the model",
                _ => "Working",
            };
            let line = widget::row::with_capacity(2)
                .spacing(s.space_xs)
                .align_y(Alignment::Center)
                .push(widget::progress_bar::indeterminate_circular().size(18.0))
                .push(text::caption(format!("{now}, {} s", e.started.elapsed().as_secs())));
            return c.push(line).into();
        };
        c = c.push(match kind.as_str() {
            "cancelled" => selectable_text("Stopped."),
            LOST => selectable_text("The AgentOS service stopped before this was done."),
            "error" => selectable_text(format!("This did not work: {answer}")),
            _ => selectable_text(answer),
        });
        let mut row = widget::row::with_capacity(4).spacing(s.space_xs).align_y(Alignment::Center);
        if kind == LOST && !e.answer {
            row = row.push(button::suggested("Send again").on_press(Message::Again(i)));
        } else if e.id.is_some() {
            for (name, value) in [("Good", "good"), ("Wrong", "wrong")] {
                let on = e.rating == value;
                let b = if on { button::suggested(name) } else { button::text(name) };
                row = row.push(b.on_press(Message::Mark(i, if on { "" } else { value })));
            }
        }
        if !e.steps.is_empty() {
            row = row.push(button::text(if e.folded { "Show steps" } else { "Hide steps" }).on_press(Message::Fold(i)));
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

    fn view_state(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center);
        let retry = |label| button::text(label).on_press(Message::Load);
        match self.state.as_str() {
            "ready" if self.question().is_some() => row.push(text::caption("It waits for your answer.")).push(button::text("Ask something else").on_press(Message::NewTopic)),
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
                return self.send(request);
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
            Message::Opened => return text_input::focus(self.input_id.clone()),
            Message::Load => return self.load(),
            Message::Lost(list) => {
                for (id, request) in list {
                    // A window that stayed open has it already.
                    if self.entry(id).is_none() {
                        let mut e = Entry::new(Some(id), request, false);
                        e.finish(LOST, String::new());
                        self.entries.push(e);
                    }
                }
            }
            Message::Again(i) => {
                if let Some((k, t)) = &mut self.entries[i].end {
                    (*k, *t) = ("error".into(), "the service stopped. It was sent again.".into());
                }
                let request = self.entries[i].request.clone();
                return self.send(request);
            }
            Message::NewTopic => {
                self.close_question();
                let new = self.call(|a| async move { a.new_topic().await }, |_| Message::Nothing);
                return Task::batch([new, text_input::focus(self.input_id.clone())]);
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
        if self.entries.is_empty() {
            list = list
                .push(text::title4("What do you want to know?"))
                .push(text::body("I can search and read your files in Documents, Downloads, Desktop and Pictures, and look at the system and running programs. I cannot change anything yet."));
        }
        for (i, e) in self.entries.iter().enumerate() {
            list = list.push(self.view_entry(i, e));
        }
        let list = widget::scrollable(widget::container(widget::container(list).max_width(WIDTH)).padding(s.space_m).center_x(Length::Fill)).id(self.list_id.clone()).height(Length::Fill);

        let hint = if self.question().is_some() { "Your answer" } else { "Type a request" };
        let input = text_input(hint, &self.input).id(self.input_id.clone()).on_input(Message::Input).on_submit(|_| Message::Send).width(Length::Fill);
        let ask = button::suggested("Ask").on_press_maybe((!self.input.trim().is_empty() && self.agent.is_some()).then_some(Message::Send));
        let stop = self.can_stop().then(|| button::destructive("Stop").on_press(Message::Stop));
        let bar = widget::column::with_capacity(2)
            .spacing(s.space_xs)
            .max_width(WIDTH)
            .push(self.view_state())
            .push(widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(input).push(ask).push_maybe(stop));
        widget::column::with_capacity(2).push(list).push(widget::container(bar).padding(s.space_m).center_x(Length::Fill)).into()
    }
}
