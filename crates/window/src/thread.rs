//! A request with several turns (D113): the earlier ones above the newest, what the box says on a request
//! page, the workflow that helps, "Delete", and the offer to save a longer way.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, selectable_text, text};

use crate::process::{State, badge, word};
use crate::request::{Entry, Step};
use crate::{App, LOST, Message, flows, service};

#[derive(Debug, Clone)]
pub struct Earlier {
    pub id: Option<i64>,
    pub words: String,
    /// The user typed it below the turn before; else it is a "Continue".
    follow: bool,
    claude: bool,
    kind: String,
    answer: String,
    seconds: f64,
    steps: Vec<(String, String)>,
    changes: Vec<service::Row>,
    pub show: bool,
}

impl Earlier {
    pub fn of(e: &Entry) -> Earlier {
        let (kind, answer) = e.end.clone().unwrap_or_default();
        let steps = e.steps.iter().map(|s| (s.kind.clone(), s.text.clone())).collect();
        Earlier { id: e.id, words: e.request.clone(), follow: e.follow, claude: e.claude, kind, answer, seconds: e.seconds, steps, changes: e.changes.clone(), show: false }
    }
}

/// One request of a thread as the service keeps it: number, words, typed below the one before, and the rest.
pub type Read = (i64, String, bool, service::Past, service::Rest);

pub async fn read(a: service::AgentProxy<'static>, id: i64) -> zbus::Result<(Vec<Read>, String)> {
    let (chain, reference) = a.thread(id).await?;
    let mut out = Vec::new();
    for (id, words, follow) in chain {
        let (past, rest) = a.request(id).await?;
        out.push((id, words, follow, past, rest));
    }
    Ok((out, reference))
}

pub fn put(e: &mut Entry, mut turns: Vec<Read>, reference: String) {
    e.reference = reference;
    let Some((_, words, follow, ..)) = turns.pop() else { return };
    (e.request, e.follow) = (words, follow);
    let shown: Vec<i64> = e.earlier.iter().filter(|t| t.show).filter_map(|t| t.id).collect();
    e.earlier = turns
        .into_iter()
        .map(|(id, words, follow, past, rest)| {
            let mut x = Entry::new(Some(id), words);
            x.follow = follow;
            x.fill(past, rest);
            Earlier { show: shown.contains(&id), ..Earlier::of(&x) }
        })
        .collect();
}

/// The list at the box, from the workflows as the service gives them.
pub fn choices(list: &[flows::Flow]) -> (Vec<String>, Vec<String>) {
    let mut out = (vec!["None".to_string()], vec![String::new()]);
    for f in list.iter().filter(|f| f.trouble.is_empty()) {
        out.0.push(crate::short(&f.title, 50));
        out.1.push(f.name.clone());
    }
    out
}

impl Entry {
    /// The words that began its thread.
    pub fn title(&self) -> &str {
        self.earlier.first().map_or(&self.request, |t| &t.words)
    }
}

impl App {
    /// The turns before the shown one, each with its answer, and the words of the shown one.
    pub fn view_earlier<'a>(&'a self, i: usize, e: &'a Entry) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(2 * e.earlier.len() + 1).spacing(s.space_s);
        for (k, t) in e.earlier.iter().enumerate() {
            if k > 0 && t.follow {
                c = c.push(mine(&t.words));
            }
            let (state, how) = match t.kind.as_str() {
                "error" => (State::Failed, "Did not work"),
                LOST => (State::Failed, "Broke off"),
                "cancelled" => (State::NotYet, "Stopped"),
                "stopped" => (State::Waits, "Not finished"),
                _ => (State::Done, "Done"),
            };
            let calls = t.steps.iter().filter(|x| x.0 == "call").count();
            let steps = match calls {
                0 => String::new(),
                1 => "  ·  1 step".into(),
                n => format!("  ·  {n} steps"),
            };
            let by = format!("{}  ·  {}{steps}", if t.claude { "With Claude" } else { "On this computer" }, crate::time::span(t.seconds));
            let top = widget::row::with_capacity(4)
                .spacing(s.space_s)
                .align_y(Alignment::Center)
                .push(crate::art::tile(if t.claude { "claude_logs" } else { "reply" }, 24.0))
                .push(widget::container(word(by)).width(Length::Fill))
                .push_maybe((!t.steps.is_empty()).then(|| button::text(if t.show { "Hide steps" } else { "Show steps" }).on_press(Message::EarlierSteps(i, k))))
                .push(badge(state, how));
            let mut body = widget::column::with_capacity(4).spacing(s.space_xs).push(top);
            if !t.answer.is_empty() {
                body = body.push(selectable_text(&t.answer));
            }
            for (id, _, _, _, _, result, can_undo, _) in t.changes.iter().filter(|c| c.6) {
                body = body.push(widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(selectable_text(result).width(Length::Fill)).push_maybe(can_undo.then(|| button::standard("Undo").on_press(Message::Undo(*id)))));
            }
            if t.show {
                for (kind, line) in t.steps.iter().filter(|x| !["thinking", "offer"].contains(&x.0.as_str())) {
                    let line = match kind.as_str() {
                        "question" => format!("I asked: {line}"),
                        "answer" | "told" => format!("You: {line}"),
                        _ => line.clone(),
                    };
                    body = body.push(text::caption(line));
                }
            }
            c = c.push(crate::process::card(widget::container(body).padding(s.space_s), None));
        }
        c.push_maybe(e.follow.then(|| mine(&e.request))).into()
    }

    /// Above the box on a request page: whether it goes on, and the way to start a new one.
    pub fn view_goes_on(&self, goes_on: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        widget::row::with_capacity(3)
            .spacing(s.space_xs)
            .align_y(Alignment::Center)
            .push(widget::icon::from_name("go-next-symbolic").size(16).icon())
            .push(text::body(if goes_on { "Goes on with this request" } else { "What you send now starts a new request" }).width(Length::Fill))
            .push_maybe(goes_on.then(|| button::text("New request instead").on_press(Message::New)))
            .into()
    }

    pub fn view_reference(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let chosen = self.references.1.iter().position(|n| *n == self.reference).unwrap_or(0);
        widget::row::with_capacity(2)
            .spacing(s.space_xs)
            .align_y(Alignment::Center)
            .push(text::body("Use a workflow as reference"))
            .push(widget::dropdown(&self.references.0[..], Some(chosen), Message::Reference))
            .into()
    }

    pub fn view_delete<'a>(&'a self, i: usize) -> Element<'a, Message> {
        let s = theme::spacing();
        let c = widget::column::with_capacity(3)
            .spacing(s.space_xs)
            .push(text::heading("Delete this request for good?"))
            .push(text::body("All its turns, steps and answers go, and the \"Undo\" of the changes that it made. What it changed stays changed. Saved workflows and My data stay."))
            .push(widget::row::with_capacity(2).spacing(s.space_xs).push(button::destructive("Delete").on_press(Message::Delete(i, true))).push(button::standard("Keep it").on_press(Message::Keep2(i))));
        crate::process::card(widget::container(c).padding(s.space_s), Some(State::Waits))
    }

    /// Claude went on beyond a workflow: the user says whether that way is kept.
    pub fn view_offer<'a>(&'a self, i: usize, e: &'a Entry) -> Option<Element<'a, Message>> {
        let s = theme::spacing();
        let offer: &Step = e.steps.iter().rev().find(|x| x.kind == "offer").filter(|_| !e.offered && !e.steps.iter().any(|x| x.kind == "workflow"))?;
        let version = (!offer.text.is_empty()).then(|| button::standard(format!("New version of \"{}\"", crate::short(&offer.text, 40))).on_press(Message::SaveWay(i, Some(true))));
        let buttons = widget::flex_row(
            [version.map(Element::from), Some(button::standard("New workflow").on_press(Message::SaveWay(i, Some(false))).into()), Some(button::text("Do not save").on_press(Message::SaveWay(i, None)).into())].into_iter().flatten().collect(),
        )
        .row_spacing(s.space_xxs)
        .column_spacing(s.space_xs);
        let c = widget::column::with_capacity(2).spacing(s.space_xs).push(text::heading("Save the way that Claude went?")).push(buttons);
        Some(crate::process::card(widget::container(c).padding(s.space_s), None))
    }
}

/// What the user wrote, at the right side.
fn mine<'a>(t: &'a str) -> Element<'a, Message> {
    let s = theme::spacing();
    let bubble = widget::container(selectable_text(t)).padding([s.space_xs, s.space_s]).max_width(560.0).class(crate::process::surface(Some(State::Running)));
    widget::container(bubble).width(Length::Fill).align_x(Alignment::End).into()
}
