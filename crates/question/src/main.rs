//! agentos-question: asks the user about one change (D70). Only agentos-agentd starts it. The
//! question comes in, and the answer goes out, over the socket that is our standard input.
//! Closing the window is not an answer.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use cosmic::app::{Core, Settings, Task};
use cosmic::iced::{Alignment, Event, Length, Size, Subscription, window};
use cosmic::prelude::*;
use cosmic::widget::{self, button, text};
use cosmic::{executor, theme};

/// A click that was meant for another window must not allow anything.
const WAIT: Duration = Duration::from_secs(1);

enum Part {
    /// Label and value.
    Row(String, String),
    /// Label and a longer text.
    Text(String, String),
    Warning(String),
}

struct Question {
    dark: bool,
    title: String,
    parts: Vec<Part>,
    request: String,
    /// What the buttons answer.
    last: String,
    /// The words on the buttons.
    yes: String,
    no: String,
    /// What "Allow all" means. Empty = there is no such button.
    all: String,
}

/// The light look of libcosmic, with a whiter background (D108).
fn light() -> cosmic::Theme {
    use cosmic::cosmic_theme::{ThemeBuilder, palette::Srgba};
    let grey = |v: f32| Srgba::new(v, v, v, 1.0);
    cosmic::Theme::custom(std::sync::Arc::new(ThemeBuilder::light().bg_color(grey(0.965)).primary_container_bg(grey(1.0)).build()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Other programs of this user cannot look into this process or take its socket.
    // SAFETY: plain integer arguments, no memory is touched.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let socket = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    socket.peer_addr().map_err(|_| "only the AgentOS service starts this")?;
    let mut lines = BufReader::new(socket.try_clone()?);
    let q = read(&mut lines)?;
    // The service is gone, or it no longer needs the answer.
    std::thread::spawn(move || {
        let _ = lines.read(&mut [0; 1]);
        std::process::exit(0);
    });
    let settings = Settings::default().size(Size::new(700.0, 560.0)).default_icon_theme("Adwaita").theme(if q.dark { cosmic::Theme::dark() } else { light() });
    cosmic::app::run::<App>(settings, Flags { q, socket })?;
    Ok(())
}

/// Lines of a letter, a tab and a text, up to a line with a dot.
fn read(from: &mut impl BufRead) -> Result<Question, Box<dyn std::error::Error>> {
    let mut q = Question { dark: false, title: String::new(), parts: vec![], request: String::new(), last: "Allow this once? Closing the window is not an answer.".into(), yes: "Allow".into(), no: "Deny".into(), all: String::new() };
    let mut label = String::new();
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 {
            return Err("the question was cut short".into());
        }
        let line = line.trim_end_matches('\n');
        if line == "." {
            break;
        }
        let (kind, value) = line.split_once('\t').ok_or("the question cannot be read")?;
        let value = unescape(value);
        match kind {
            "S" => q.dark = value == "dark",
            "T" => q.title = value,
            "R" => q.request = value,
            "Q" => q.last = value,
            "Y" => q.yes = value,
            "N" => q.no = value,
            "A" => q.all = value,
            "K" | "L" => label = value,
            "V" => q.parts.push(Part::Row(std::mem::take(&mut label), value)),
            "B" => q.parts.push(Part::Text(std::mem::take(&mut label), value)),
            "W" => q.parts.push(Part::Warning(value)),
            // Never hide a part that we do not know.
            _ => return Err("the question has an unknown part".into()),
        }
    }
    if q.title.is_empty() { Err("the question is empty".into()) } else { Ok(q) }
}

fn unescape(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars());
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

struct Flags {
    q: Question,
    socket: UnixStream,
}

#[derive(Clone, Debug)]
enum Message {
    Opened,
    Tick,
    Allow,
    All,
    Deny,
}

struct App {
    core: Core,
    q: Question,
    socket: UnixStream,
    opened: Option<Instant>,
    ready: bool,
}

impl App {
    fn answer(&mut self, word: &[u8]) -> ! {
        let sent = self.socket.write_all(word);
        std::process::exit(sent.is_err() as i32)
    }
}

impl cosmic::Application for App {
    type Executor = executor::Default;
    type Flags = Flags;
    type Message = Message;
    const APP_ID: &'static str = "org.agentos.Question";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, f: Flags) -> (Self, Task<Message>) {
        let mut app = App { core, q: f.q, socket: f.socket, opened: None, ready: false };
        app.set_header_title("AgentOS asks".into());
        let title = match app.core.main_window_id() {
            Some(w) => app.set_window_title("AgentOS asks".into(), w),
            None => Task::none(),
        };
        (app, title)
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.ready {
            return Subscription::none();
        }
        let opened = cosmic::iced::event::listen_with(|e, _, _| matches!(e, Event::Window(window::Event::Opened { .. })).then_some(Message::Opened));
        Subscription::batch([opened, cosmic::iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick)])
    }

    fn update(&mut self, m: Message) -> Task<Message> {
        match m {
            Message::Opened => self.opened = self.opened.or(Some(Instant::now())),
            Message::Tick => self.ready |= self.opened.is_some_and(|o| o.elapsed() >= WAIT),
            Message::Allow if self.ready => self.answer(b"allow\n"),
            Message::All if self.ready => self.answer(b"all\n"),
            Message::Allow | Message::All => {}
            Message::Deny => self.answer(b"deny\n"),
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mono = |t: &'_ str| text(t.to_string()).font(cosmic::font::mono());
        let mut list = widget::column::with_capacity(self.q.parts.len() + 3).spacing(s.space_s).width(Length::Fill).push(text::title4(&self.q.title));
        for p in &self.q.parts {
            list = list.push(match p {
                Part::Row(k, v) => Element::from(
                    widget::row::with_capacity(2).spacing(s.space_s).push(widget::container(text::body(k)).width(Length::Fixed(120.0))).push(widget::container(mono(v)).width(Length::Fill)),
                ),
                Part::Text(k, v) => widget::column::with_capacity(2)
                    .spacing(s.space_xxs)
                    .push(text::body(k))
                    .push(widget::container(mono(v)).padding(s.space_xs).width(Length::Fill).class(theme::Container::Card))
                    .into(),
                Part::Warning(w) => widget::warning(w.as_str()).into(),
            });
        }
        if !self.q.request.is_empty() {
            list = list.push(text::caption(format!("Your request: {}", self.q.request)));
        }
        let mut foot = widget::column::with_capacity(2).spacing(s.space_xs);
        let list = widget::scrollable(widget::container(list).padding(s.space_m)).height(Length::Fill);
        if !self.q.all.is_empty() {
            foot = foot.push(text::caption(&self.q.all));
        }
        let bar = widget::row::with_capacity(4)
            .spacing(s.space_s)
            .align_y(Alignment::Center)
            .push(widget::container(text::caption(&self.q.last)).width(Length::Fill))
            .push(button::standard(&self.q.no).on_press(Message::Deny))
            .push_maybe((!self.q.all.is_empty()).then(|| button::standard("Allow all").on_press_maybe(self.ready.then_some(Message::All))))
            .push(button::suggested(&self.q.yes).on_press_maybe(self.ready.then_some(Message::Allow)));
        widget::column::with_capacity(2).push(list).push(widget::container(foot.push(bar)).padding(s.space_m)).into()
    }
}
