//! One request and what came of it: its steps, a question, the answer, what was changed.

use std::time::Instant;

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, icon, selectable_text, text, text_input};

use crate::pages::action_word;
use crate::{ANSWER_TO_CLAUDE, App, LOST, Message, claude_button, service, short};

/// Kinds of steps that stand under the answer, not among the steps.
const AFTER: [&str; 2] = ["files", "workflow"];
/// Lines of an answer before it is cut, and characters that count as one line.
const LINES: usize = 40;
const WIDE: usize = 100;

pub struct Step {
    pub n: u32,
    pub kind: String,
    pub text: String,
}

pub struct Entry {
    /// Known when the service has answered `Ask`.
    pub id: Option<i64>,
    pub request: String,
    /// It undoes something, so it cannot be sent again.
    pub undo: bool,
    /// Claude does it.
    pub claude: bool,
    /// How many requests are before it; `None` = it runs or is over.
    pub before: Option<u32>,
    pub started: Instant,
    /// The present step began here.
    pub since: Instant,
    pub steps: Vec<Step>,
    /// Kind and text, when it is over.
    pub end: Option<(String, String)>,
    pub seconds: f64,
    /// What it changed, once it is over.
    pub changes: Vec<service::Row>,
    pub show_steps: bool,
    pub show_all: bool,
    pub rating: String,
    pub note: String,
    pub note_open: bool,
    pub problem: Option<String>,
    /// The model asks the user: question and choices. The request waits.
    pub asks: Option<(String, Vec<String>)>,
    /// What stands in the field for the answer.
    pub reply: String,
}

impl Entry {
    pub fn new(id: Option<i64>, request: String) -> Entry {
        let now = Instant::now();
        Entry {
            id, request, undo: false, claude: false, before: None, started: now, since: now, steps: Vec::new(), end: None, seconds: 0.0, changes: Vec::new(),
            show_steps: false, show_all: false, rating: String::new(), note: String::new(), note_open: false, problem: None, asks: None, reply: String::new(),
        }
    }

    pub fn finish(&mut self, kind: &str, text: String) {
        self.seconds = self.started.elapsed().as_secs_f64();
        self.before = None;
        self.asks = None;
        self.end = Some((kind.to_string(), text));
    }

    /// What the service keeps of a finished request.
    pub fn fill(&mut self, (_, _, _, kind, claude): service::Past, rest: service::Rest) {
        let (answer, seconds, rating, note, steps, changes) = rest;
        self.claude = claude;
        self.end = Some((kind, answer));
        (self.seconds, self.changes) = (seconds, changes);
        if !self.note_open {
            (self.rating, self.note) = (rating, note);
        }
        self.steps = steps.into_iter().map(|(n, kind, text)| Step { n, kind, text }).collect();
    }

    /// The call that runs now: the last one, when its result is not there yet.
    fn running_call(&self) -> Option<usize> {
        let i = self.steps.iter().rposition(|s| s.kind == "call")?;
        (!self.steps[i..].iter().any(|s| ["result", "answer"].contains(&s.kind.as_str()))).then_some(i)
    }
}

/// The start of a long text, if it is longer than `LINES`.
fn cut(t: &str) -> Option<String> {
    let mut left = LINES;
    let mut out = String::new();
    for l in t.lines() {
        let n = l.chars().count();
        if n.div_ceil(WIDE).max(1) > left {
            out.extend(l.chars().take(left * WIDE));
            return Some(out.trim_end().to_string() + " …");
        }
        left -= n.div_ceil(WIDE).max(1);
        out += l;
        out.push('\n');
    }
    None
}

impl App {
    /// The request waits for the user: a question, or a change that needs an OK.
    pub fn needs_user(&self, e: &Entry) -> bool {
        e.end.is_none() && (e.asks.is_some() || self.waits(e).is_some_and(|(s, _)| s != "locked"))
    }

    fn view_steps<'a>(&'a self, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(e.steps.len()).spacing(s.space_xxs);
        // The question that is open stands in its card, and the present step in the line below.
        let open = e.asks.as_ref().and_then(|_| e.steps.iter().rposition(|s| s.kind == "question"));
        let now = if e.end.is_none() { e.running_call() } else { None };
        for (i, step) in e.steps.iter().enumerate().filter(|(i, s)| !AFTER.contains(&s.kind.as_str()) && s.kind != "thinking" && Some(*i) != open && Some(*i) != now) {
            let line = |mark: &'static str, t: Element<'a, Message>| Element::from(widget::row::with_capacity(2).spacing(s.space_xs).push(icon::from_name(mark).size(16).icon()).push(t));
            let next = e.steps[i + 1..].iter().find(|s| s.kind == "result").filter(|r| r.n == step.n);
            let bad = next.is_some_and(|r| ["Failed", "Blocked", "You said no", "Not possible"].iter().any(|b| r.text.starts_with(b)));
            c = c.push(match step.kind.as_str() {
                "call" => line(if bad { "dialog-warning-symbolic" } else { "object-select-symbolic" }, selectable_text(&step.text).into()),
                "result" => widget::container(selectable_text(&step.text).size(12.0)).padding([0, 0, 0, s.space_m]).into(),
                "question" => line("dialog-question-symbolic", selectable_text(format!("I asked: {}", step.text)).into()),
                "answer" => widget::container(selectable_text(format!("You: {}", step.text))).padding([0, 0, 0, s.space_m]).into(),
                _ => text::caption(&step.text).into(),
            });
        }
        c.into()
    }

    /// What happens now, for a request that is not over.
    fn view_now<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        if let Some((question, options)) = &e.asks {
            return self.view_question(i, e, question, options);
        }
        let row = widget::row::with_capacity(4).spacing(s.space_xs).align_y(Alignment::Center);
        let stop = |word| e.id.map(|id| button::standard(word).on_press(Message::Stop(id)));
        if let Some((state, what)) = self.waits(e) {
            let (line, show) = match state {
                "locked" => ("Waiting until another change to the same file is over".to_string(), false),
                _ => (format!("Waiting for your OK: {what}"), true),
            };
            let show = e.id.filter(|_| show).map(|id| button::suggested("Show question").on_press(Message::ShowQuestion(id)));
            return row.push(text::body(line).width(Length::Fill)).push_maybe(show).push_maybe(stop("Cancel")).into();
        }
        if let Some(n) = e.before {
            return row.push(text::body(format!("Waiting, {n} before it")).width(Length::Fill)).push_maybe(stop("Cancel")).into();
        }
        let now = match (e.running_call(), self.state.as_str()) {
            (Some(k), _) => e.steps[k].text.clone(),
            (None, _) if e.undo => "Undoing it".into(),
            (None, _) if e.claude => "Claude is thinking".into(),
            (None, "loading") => "Loading the model".into(),
            (None, "waiting" | "failed" | "off") => format!("Waiting for the model. {}", self.state_text.trim_end_matches('.')),
            _ => "Thinking".into(),
        };
        // No moving picture: the seconds show that it goes on, and drawing costs processor time.
        row.push(icon::from_name("content-loading-symbolic").size(16).icon())
            .push(text::body(format!("{}, {} s", short(&now, 200), e.since.elapsed().as_secs())).width(Length::Fill))
            .push_maybe(stop("Stop"))
            .into()
    }

    fn view_changes_of<'a>(&'a self, e: &'a Entry) -> Option<Element<'a, Message>> {
        let s = theme::spacing();
        let done = e.changes.iter().filter(|c| ["done", "undone", "failed", "unknown"].contains(&c.4.as_str()));
        let mut c = widget::column::with_capacity(e.changes.len()).spacing(s.space_xxs);
        let mut n = 0;
        for (id, _, action, target, state, result, can_undo, _) in done {
            // A page that was read is no change that the user looks for.
            if ["web.find", "web.open"].contains(&action.as_str()) {
                continue;
            }
            n += 1;
            let line = match state.as_str() {
                "done" => result.clone(),
                "undone" => format!("{result} (undone)"),
                "failed" => format!("Not done: {}: {target}", action_word(action)),
                _ => format!("Not sure if it was done: {}: {target}", action_word(action)),
            };
            let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(selectable_text(line).width(Length::Fill));
            c = c.push(row.push_maybe(can_undo.then(|| button::standard("Undo").on_press(Message::Undo(*id)))));
        }
        (n > 0).then(|| widget::container(c).padding(s.space_s).width(Length::Fill).class(theme::Container::Card).into())
    }

    pub fn view_request<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let c = widget::column::with_capacity(8).spacing(s.space_s).push(text::heading(&e.request));
        let Some((kind, answer)) = &e.end else {
            return c.push_maybe((!e.steps.is_empty()).then(|| self.view_steps(e))).push(self.view_now(i, e)).into();
        };
        let failed = kind == "error";
        let whole = match kind.as_str() {
            "cancelled" => "Stopped.",
            LOST => "The AgentOS service stopped before this was done.",
            "" => "",
            _ => answer,
        };
        let part = if e.show_all { None } else { cut(whole) };
        let mut c = c
            .push_maybe(failed.then(|| widget::row::with_capacity(2).spacing(s.space_xs).push(icon::from_name("dialog-warning-symbolic").size(16).icon()).push(text::body("This did not work."))))
            .push(match &part {
                Some(p) => selectable_text(p.clone()),
                None => selectable_text(whole),
            })
            .push_maybe(part.is_some().then(|| button::text("Show all").on_press(Message::ShowAll(i))));
        // From the service, not from the model.
        c = match self.view_changes_of(e) {
            Some(changes) => c.push(changes),
            None => c.push_maybe(e.steps.iter().find(|s| s.kind == "files" && !self.folders.1.is_empty()).map(|f| text::caption(&f.text))),
        };
        c = c.push_maybe(e.steps.iter().rev().find(|s| s.kind == "workflow").map(|w| text::caption(&w.text)));
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        if !e.undo && (failed || kind == LOST || kind == "cancelled") {
            buttons.push(button::standard(if kind == LOST { "Send again" } else { "Try again" }).on_press(Message::Again(i, e.claude)).into());
        }
        if e.claude && failed {
            buttons.push(button::standard("Use the local model").on_press(Message::Again(i, false)).into());
        }
        // The local model did not manage: Claude shows how.
        if self.claude && !e.claude && !e.undo && ["reply", "suggest", "stopped", "error"].contains(&kind.as_str()) {
            buttons.push(claude_button(button::text("Let Claude do it").on_press(Message::Again(i, true))));
        }
        if e.id.is_some() && !failed && kind != LOST {
            for (name, value) in [("Good", "good"), ("Wrong", "wrong")] {
                let on = e.rating == value;
                // Never by colour alone.
                let b = if on { button::standard(name).leading_icon(icon::from_name("object-select-symbolic").size(16)) } else { button::text(name) };
                buttons.push(b.on_press(Message::Mark(i, if on { "" } else { value })).into());
            }
        }
        if e.steps.iter().any(|s| !AFTER.contains(&s.kind.as_str())) {
            buttons.push(button::text(if e.show_steps { "Hide steps" } else { "Show steps" }).on_press(Message::Steps(i)).into());
        }
        buttons.push(widget::container(text::caption(format!("{:.0} s", e.seconds))).padding(s.space_xxs).into());
        c = c.push(widget::flex_row(buttons).row_spacing(s.space_xxs).column_spacing(s.space_xs));
        if e.note_open {
            c = c.push(text_input("What should it have done? (optional, Enter saves)", &e.note).id(self.note_id.clone()).on_input(move |t| Message::Note(i, t)).on_submit(move |_| Message::SaveNote(i)));
        } else if e.rating == "wrong" && !e.note.is_empty() {
            c = c.push(text::caption(format!("Your note: {}", e.note)));
        }
        c.push_maybe(e.problem.as_ref().map(text::caption)).push_maybe(e.show_steps.then(|| self.view_steps(e))).into()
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
        let card = widget::column::with_capacity(7)
            .spacing(s.space_s)
            .push(text::caption_heading("Question"))
            .push(selectable_text(question))
            .push(widget::flex_row(buttons).row_spacing(s.space_xs).column_spacing(s.space_xs))
            .push(widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(field).push(send))
            .push_maybe(e.claude.then(|| text::caption(ANSWER_TO_CLAUDE)))
            .push_maybe(e.problem.as_ref().map(text::caption));
        let foot = widget::row::with_capacity(2)
            .spacing(s.space_xs)
            .align_y(Alignment::Center)
            .push(text::caption("This request waits for your answer."))
            .push_maybe(e.id.map(|id| button::text("Cancel").on_press(Message::Stop(id))));
        widget::column::with_capacity(2)
            .spacing(s.space_xs)
            .push(widget::container(card).padding(s.space_s).width(Length::Fill).class(theme::Container::Card))
            .push(foot)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_answers_are_cut() {
        assert_eq!(cut("short\n\ntext"), None);
        assert_eq!(cut(&"x\n".repeat(LINES)), None);
        assert_eq!(cut(&"x\n".repeat(LINES + 1)).unwrap().lines().count(), LINES);
        assert_eq!(cut(&"é".repeat(WIDE * LINES + 1)).unwrap().chars().count(), WIDE * LINES + 2);
    }

    #[test]
    fn the_present_step_is_the_call_without_a_result() {
        let mut e = Entry::new(None, "x".into());
        let mut add = |kind: &str| {
            e.steps.push(Step { n: 1, kind: kind.into(), text: String::new() });
            e.running_call()
        };
        assert_eq!(["claude", "call", "result", "call", "thinking", "result"].map(&mut add), [None, Some(1), None, Some(3), Some(3), None]);
    }
}
