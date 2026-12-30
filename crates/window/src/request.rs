//! One request and what came of it: its steps, a question, the answer, what was changed.

use std::time::Instant;

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, icon, radio, selectable_text, text, text_input};

use crate::pages::action_word;
use crate::process::{State, badge, word};
use crate::{ANSWER_TO_CLAUDE, App, LOST, Message, claude_button, claude_too, service, short};

/// Kinds of steps that stand under the answer, not among the steps.
const AFTER: [&str; 3] = ["files", "workflow", "offer"];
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
    /// The request asks the user, and waits.
    pub asks: Option<Card>,
    /// The saved workflow that was used or written; may be empty.
    pub workflow: String,
    /// Claude could do it.
    pub for_claude: bool,
    /// What it had done before it broke off. Empty = it cannot go on.
    pub stopped: String,
    /// The Process tab is shown; its data, and the cards that the user opened or closed.
    pub process: bool,
    pub run: Option<crate::process::Run>,
    pub run_problem: String,
    pub parts: std::collections::HashSet<usize>,
    /// What the user types for a run that is stuck. It stays when the service sends something new.
    pub tell: crate::fix::Typed,
    /// "Pause" was clicked, and the present step is not over.
    pub pausing: bool,
    /// The card of a run that was just told how to go on, until the service took it.
    pub fixing: Option<Card>,
    /// What the user said to this run may be remembered for the next one; and what came of the last one.
    pub keep: Option<crate::fix::Keep>,
    pub kept: String,
    /// The turns of its thread before this one, and whether the user typed this one below them.
    pub earlier: Vec<crate::thread::Earlier>,
    pub follow: bool,
    /// The workflow that helps it; empty = none.
    pub reference: String,
    /// "Delete" was clicked, and not yet confirmed.
    pub deleting: bool,
    /// The offer to save the longer way was answered.
    pub offered: bool,
}

/// One or more questions, and what the user has picked or typed so far.
pub struct Card {
    /// `model`, `claude`, `saved` = what a saved workflow needs, `secret` = a value for the keyring, or `vault` =
    /// which of two saved values is right.
    pub kind: String,
    /// The answer is saved in My data under this key; may be empty.
    pub key: String,
    pub questions: Vec<Asked>,
}

#[derive(Default)]
pub struct Asked {
    pub text: String,
    pub options: Vec<String>,
    /// What stands in its field.
    pub reply: String,
    /// The choice; empty = "It is in my request".
    pub picked: Option<String>,
    pub always: bool,
}

impl Asked {
    /// What was typed counts before what was picked.
    fn answer(&self) -> Option<String> {
        let t = self.reply.trim();
        if t.is_empty() { self.picked.clone() } else { Some(t.to_string()) }
    }
}

impl Card {
    /// The request is stuck or paused, and asks nothing.
    pub fn held(&self) -> bool {
        [crate::fix::STUCK, crate::fix::PAUSED].contains(&self.kind.as_str())
    }

    pub fn new(kind: String, questions: Vec<(String, Vec<String>)>) -> Card {
        let (kind, key) = kind.split_once(':').map_or((kind.clone(), String::new()), |(a, b)| (a.into(), b.into()));
        Card { kind, key, questions: questions.into_iter().map(|(text, options)| Asked { text, options, ..Asked::default() }).collect() }
    }

    /// All answers, if none is missing.
    pub fn answers(&self) -> Option<Vec<(String, bool)>> {
        // What is typed for a secret one goes nowhere but the keyring.
        self.questions.iter().map(|q| if self.kind == "secret" { q.picked.clone() } else { q.answer() }.map(|t| (t, q.always))).collect()
    }
}

impl Entry {
    pub fn new(id: Option<i64>, request: String) -> Entry {
        let now = Instant::now();
        Entry {
            id, request, undo: false, claude: false, before: None, started: now, since: now, steps: Vec::new(), end: None, seconds: 0.0, changes: Vec::new(),
            show_steps: false, show_all: false, rating: String::new(), note: String::new(), note_open: false, problem: None, asks: None, workflow: String::new(), for_claude: false, stopped: String::new(),
            process: false, run: None, run_problem: String::new(), parts: Default::default(), tell: Default::default(), pausing: false, fixing: None, keep: None, kept: String::new(), earlier: Vec::new(), follow: false, reference: String::new(), deleting: false, offered: false,
        }
    }

    pub fn finish(&mut self, kind: &str, text: String) {
        self.seconds = self.started.elapsed().as_secs_f64();
        self.before = None;
        (self.asks, self.fixing, self.pausing) = (None, None, false);
        self.end = Some((kind.to_string(), text));
    }

    /// What the service keeps of a finished request.
    pub fn fill(&mut self, (_, _, _, kind, claude): service::Past, rest: service::Rest) {
        let (answer, seconds, rating, note, steps, changes, workflow, for_claude) = rest;
        (self.workflow, self.for_claude) = (workflow, for_claude);
        self.claude = claude;
        self.end = Some((kind, answer));
        (self.seconds, self.changes) = (seconds, changes);
        if !self.note_open {
            (self.rating, self.note) = (rating, note);
        }
        self.steps = steps.into_iter().map(|(n, kind, text)| Step { n, kind, text }).collect();
    }

    /// What the user said to it when it was stuck or paused.
    pub fn told(&self) -> bool {
        self.steps.iter().any(|s| s.kind == "told")
    }

    /// Claude thinks now: the request is its own, or it has a part of it.
    fn by_claude(&self) -> bool {
        self.claude || self.steps.iter().rev().find(|s| ["lent", "back"].contains(&s.kind.as_str())).is_some_and(|s| s.kind == "lent")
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
        let open = e.asks.as_ref().filter(|c| !["saved", "vault"].contains(&c.kind.as_str())).and_then(|_| e.steps.iter().rposition(|s| s.kind == "question"));
        let now = if e.end.is_none() { e.running_call() } else { None };
        for (i, step) in e.steps.iter().enumerate().filter(|(i, s)| !AFTER.contains(&s.kind.as_str()) && s.kind != "thinking" && Some(*i) != open && Some(*i) != now) {
            let line = |mark: &'static str, t: Element<'a, Message>| Element::from(widget::row::with_capacity(2).spacing(s.space_xs).push(icon::from_name(mark).size(16).icon()).push(t));
            let next = e.steps[i + 1..].iter().find(|s| s.kind == "result").filter(|r| r.n == step.n);
            let bad = next.is_some_and(|r| ["Failed", "Blocked", "You said no", "Not possible"].iter().any(|b| r.text.starts_with(b)));
            c = c.push(match step.kind.as_str() {
                "call" => line(if bad { "dialog-warning-symbolic" } else { "object-select-symbolic" }, selectable_text(&step.text).into()),
                "result" => widget::container(selectable_text(&step.text).size(12.0)).padding([0, 0, 0, s.space_m]).into(),
                "question" => line("dialog-question-symbolic", selectable_text(format!("I asked: {}", step.text)).into()),
                "answer" | "told" => widget::container(selectable_text(format!("You: {}", step.text))).padding([0, 0, 0, s.space_m]).into(),
                _ => text::caption(&step.text).into(),
            });
        }
        c.into()
    }

    /// What happens now, for a request that is not over.
    fn view_now<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        if let Some(card) = &e.asks {
            if card.held() {
                return self.view_fix(i, e, card);
            }
            return self.view_card(i, e, card);
        }
        let row = widget::row::with_capacity(5).spacing(s.space_xs).align_y(Alignment::Center);
        let stop = |word| e.id.map(|id| button::standard(word).on_press(Message::Stop(id)));
        // The present step is always finished first.
        let pause = (!e.undo && e.id.is_some()).then(|| button::standard(if e.pausing { "Pauses after this step" } else { "Pause" }).on_press_maybe((!e.pausing).then_some(Message::Pause(i))));
        if let Some((state, what)) = self.waits(e) {
            let (line, show) = match state {
                "locked" => ("Waiting until another change to the same file is over".to_string(), false),
                _ => (format!("Waiting for your OK: {what}"), true),
            };
            let show = e.id.filter(|_| show).map(|id| button::suggested("Show question").on_press(Message::ShowQuestion(id)));
            return row.push(text::body(line).width(Length::Fill)).push_maybe(show).push_maybe(pause).push_maybe(stop("Cancel")).into();
        }
        if let Some(n) = e.before {
            return row.push(text::body(format!("Waiting, {n} before it")).width(Length::Fill)).push_maybe(stop("Cancel")).into();
        }
        let now = match (e.running_call(), self.state.as_str()) {
            (Some(k), _) => e.steps[k].text.clone(),
            (None, _) if e.undo => "Undoing it".into(),
            (None, _) if e.by_claude() => "Claude is thinking".into(),
            (None, "loading") => "Loading the model".into(),
            (None, "waiting" | "failed" | "off") => format!("Waiting for the model. {}", self.state_text.trim_end_matches('.')),
            _ => "Thinking".into(),
        };
        // No moving picture: the seconds show that it goes on, and drawing costs processor time.
        row.push(icon::from_name("content-loading-symbolic").size(16).icon())
            .push(text::body(format!("{}, {} s", short(&now, 200), e.since.elapsed().as_secs())).width(Length::Fill))
            .push_maybe(pause)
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
        (n > 0).then(|| widget::container(c).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None)).into())
    }

    pub fn view_request<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let delete = (e.id.is_some() && !e.undo && e.end.is_some()).then(|| button::text("Delete").leading_icon(icon::from_name("user-trash-symbolic").size(16)).on_press(Message::Delete(i, false)));
        let head = widget::row::with_capacity(2).align_y(Alignment::Center).push(text::title4(e.title()).width(Length::Fill)).push_maybe(delete);
        let mut c = widget::column::with_capacity(10).spacing(s.space_s).push(head).push_maybe((e.id.is_some() && !e.undo).then(|| crate::process::tabs(i, e.process)));
        if e.deleting {
            c = c.push(self.view_delete(i));
        }
        if !e.earlier.is_empty() && !e.process {
            c = c.push(self.view_earlier(i, e));
        }
        if e.process {
            // A question can be answered from both tabs.
            return c.push(self.view_process(i, e, if e.end.is_none() { Some(self.view_now(i, e)) } else { self.view_continue(i, e).or_else(|| self.view_keep(i, e)) })).into();
        }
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
        // Who did it and how it ended, then the answer itself.
        let (state, how) = match kind.as_str() {
            "error" => (State::Failed, "Did not work"),
            LOST => (State::Failed, "Broke off"),
            "cancelled" => (State::NotYet, "Stopped"),
            "stopped" => (State::Waits, "Not finished"),
            _ => (State::Done, "Done"),
        };
        let by = format!("{}  ·  {}", if e.claude { "With Claude" } else { "On this computer" }, crate::time::span(e.seconds));
        let top = widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(crate::art::tile(if e.claude { "claude_logs" } else { "reply" }, 32.0)).push(widget::column::with_capacity(2).width(Length::Fill).push(text::heading("Answer")).push(word(by))).push(badge(state, how));
        let said = selectable_text(part.clone().unwrap_or_else(|| whole.to_string())).size(15.0);
        let answer = widget::column::with_capacity(3).spacing(s.space_s).push(top).push(said).push_maybe(part.is_some().then(|| button::text("Show all").on_press(Message::ShowAll(i))));
        let mut c = c.push(crate::process::card(widget::container(answer).padding(s.space_s), None));
        // Above the list of steps, which can be long.
        c = c.push_maybe(self.view_continue(i, e)).push_maybe(self.view_keep(i, e)).push_maybe(self.view_offer(i, e));
        // From the service, not from the model.
        c = match self.view_changes_of(e) {
            Some(changes) => c.push(changes),
            None => c.push_maybe(e.steps.iter().find(|s| s.kind == "files").map(|f| text::caption(&f.text))),
        };
        c = c.push_maybe(e.steps.iter().rev().find(|s| s.kind == "workflow").map(|w| text::caption(&w.text)));
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        if !e.undo && (failed || kind == LOST || kind == "cancelled") {
            buttons.push(button::standard(if !e.stopped.is_empty() { "Start over" } else if kind == LOST { "Send again" } else { "Try again" }).on_press(Message::Again(i, e.claude)).into());
        }
        if e.claude && failed {
            buttons.push(button::standard("Use the local model").on_press(Message::Again(i, false)).into());
        }
        // The local model did not manage: Claude shows how. Only what needs nothing but the web.
        let improve = e.rating == "wrong" && !e.workflow.is_empty();
        if self.claude && !e.undo && e.for_claude && (improve || !e.claude) && ["reply", "suggest", "stopped", "error"].contains(&kind.as_str()) {
            buttons.push(if improve {
                // As a request of its own, so that Claude writes the workflow again.
                claude_button(button::text("Let Claude improve it").on_press(Message::Improve(e.request.clone())))
            } else {
                claude_too(button::text("Let Claude do it").on_press(Message::Again(i, true)), if e.workflow.is_empty() { "" } else { " If you started it with the button of a workflow, the texts of that workflow and your answers go there too." })
            });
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
        c = c.push(widget::flex_row(buttons).row_spacing(s.space_xxs).column_spacing(s.space_xs));
        if improve {
            c = c.push(text::caption("The saved workflow of this request is paused. I do not use it until it is written again, or until you switch it on under Workflows."));
        }
        if e.note_open {
            c = c.push(text_input("What should it have done? (optional, Enter saves)", &e.note).id(self.note_id.clone()).on_input(move |t| Message::Note(i, t)).on_submit(move |_| Message::SaveNote(i)));
        } else if e.rating == "wrong" && !e.note.is_empty() {
            c = c.push(text::caption(format!("Your note: {}", e.note)));
        }
        c.push_maybe(e.problem.as_ref().map(text::caption)).push_maybe(e.show_steps.then(|| self.view_steps(e))).into()
    }

    /// The card of a question. It has a field of its own; the request box always starts a new request.
    /// One question is answered with one click; of several each gets its answer first.
    fn view_card<'a>(&'a self, i: usize, e: &'a Entry, card: &'a Card) -> Element<'a, Message> {
        let s = theme::spacing();
        let (one, saved) = (card.questions.len() == 1, card.kind == "saved");
        let mut c = widget::column::with_capacity(8).spacing(if one { s.space_s } else { s.space_m }).push(text::caption_heading(if one { "Question" } else { "Questions" }));
        for (k, q) in card.questions.iter().enumerate() {
            if card.kind == "secret" {
                c = c.push(self.view_secret(i, q));
                continue;
            }
            let choice = |name: String, value: String, quiet: bool| {
                let picked = q.reply.trim().is_empty() && q.picked.as_ref() == Some(&value);
                // Never by colour alone.
                let b = match (picked, quiet) {
                    (true, _) => button::standard(name).leading_icon(icon::from_name("object-select-symbolic").size(16)),
                    (_, true) => button::text(name),
                    _ => button::standard(name),
                };
                Element::from(b.on_press(Message::Pick(i, k, value)))
            };
            let mut buttons: Vec<Element<'a, Message>> = q.options.iter().map(|o| choice(short(o, 60), o.clone(), false)).collect();
            if card.kind == "vault" {
                c = c.push(selectable_text(&q.text)).push(widget::flex_row(buttons).row_spacing(s.space_xs).column_spacing(s.space_xs));
                continue;
            }
            buttons.push(choice(if saved { "It is in my request" } else { "You decide" }.into(), String::new(), true));
            let field = text_input(if q.options.is_empty() { "Your answer" } else { "Another answer" }, &q.reply).on_input(move |t| Message::Reply(i, k, t)).on_submit(move |_| Message::Answer(i)).width(Length::Fill);
            let field = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(field);
            let part = widget::column::with_capacity(4)
                .spacing(s.space_xs)
                .push(selectable_text(&q.text))
                .push(widget::flex_row(buttons).row_spacing(s.space_xs).column_spacing(s.space_xs))
                .push(field.push_maybe(one.then(|| self.send_button(i, card))))
                // Only what a saved workflow asks can be answered once for all.
                .push_maybe((card.kind != "model" && card.key.is_empty()).then(|| {
                    let r = |name, value: bool| radio(text::body(name), value, Some(q.always), move |v| Message::Keep(i, k, v));
                    widget::flex_row(vec![r("Ask me each time", false).into(), r("Always use this answer", true).into()]).row_spacing(s.space_xxs).column_spacing(s.space_m)
                }));
            c = c.push(part);
        }
        c = c.push_maybe((!one).then(|| self.send_button(i, card))).push_maybe((!card.key.is_empty()).then(|| text::caption(format!("I save your answer in My data as {}, and do not ask for it again.", card.key)))).push_maybe((card.kind == "claude").then(|| text::caption(ANSWER_TO_CLAUDE))).push_maybe(e.problem.as_ref().map(text::caption));
        let foot = widget::row::with_capacity(2)
            .spacing(s.space_xs)
            .align_y(Alignment::Center)
            .push(text::caption("This request waits for your answer."))
            .push_maybe(e.id.map(|id| button::text("Cancel").on_press(Message::Stop(id))));
        widget::column::with_capacity(2)
            .spacing(s.space_xs)
            .push(widget::container(c).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None)))
            .push(foot)
            .into()
    }

    fn send_button<'a>(&self, i: usize, card: &Card) -> Element<'a, Message> {
        button::suggested("OK").on_press_maybe(card.answers().map(|_| Message::Answer(i))).into()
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
    fn a_card_is_sent_when_each_question_has_an_answer() {
        let mut c = Card::new("saved".into(), vec![("Which day?".into(), vec!["Friday".into()]), ("From where?".into(), vec![])]);
        c.questions[0].picked = Some("Friday".into());
        c.questions[1].always = true;
        assert_eq!(c.answers(), None);
        c.questions[1].reply = " Mumbai ".into();
        assert_eq!(c.answers(), Some(vec![("Friday".into(), false), ("Mumbai".into(), true)]));
        c.questions[0].reply = "Monday".into();
        c.questions[1] = Asked { picked: Some(String::new()), ..Asked::default() };
        assert_eq!(c.answers(), Some(vec![("Monday".into(), false), (String::new(), false)]));
        let c = Card::new("claude:city".into(), vec![("City?".into(), vec![])]);
        assert_eq!((c.kind.as_str(), c.key.as_str()), ("claude", "city"));
        let mut c = Card::new("secret".into(), vec![("Number?".into(), vec!["id_number".into()])]);
        c.questions[0].reply = "X1234567".into();
        assert_eq!(c.answers(), None, "a secret value is never an answer");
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
