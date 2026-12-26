//! The saved workflows (part 3 of docs/ui-plan.md): a card for each with its state, its last run and how many
//! runs came to their end.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, container, icon, selectable_text, text};
use serde::Deserialize;

use crate::edit::{Say, state_of};
use crate::process::{State, badge, card, faint, many, word};
use crate::{App, Message, art, flow, claude_button, start, time};

/// A workflow as the service gives it (`editor::Card`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Flow {
    pub name: String,
    pub title: String,
    pub when: String,
    pub state: String,
    pub site: String,
    pub area: String,
    pub finished: bool,
    /// Why its file is not used; empty = it is right.
    pub trouble: String,
    /// It can be opened in the editor.
    pub readable: bool,
    pub last: i64,
    /// `finished`, `running`, or why the last run stopped.
    pub ended: String,
    pub runs: usize,
    pub done: usize,
    /// The last request that it got wrong.
    pub wrong: String,
}

/// The words of the filter, in their order. The first one shows all.
const KINDS: [&str; 6] = ["All", "New", "Checked", "Not finished", "Paused", "Not right"];

impl Flow {
    /// Its state as icon and word.
    fn state(&self) -> (State, &'static str) {
        if self.trouble.is_empty() { state_of(&self.state, self.finished) } else { (State::Failed, "Not right") }
    }

    /// The area whose sign it has.
    pub fn sign(&self) -> &str {
        if self.site.is_empty() { &self.area } else { "web" }
    }

    /// How many of the last runs came to their end, as a ring with the number in it.
    pub fn share<'a>(&self, size: f32) -> Option<Element<'a, Message>> {
        if self.runs == 0 {
            return None;
        }
        let t = theme::active();
        let (share, c) = (self.done as f32 / self.runs as f32, t.cosmic());
        let number = text((100 * self.done + self.runs / 2).checked_div(self.runs).unwrap_or(0).to_string()).size(size * 0.3).font(cosmic::font::semibold());
        let ring = art::ring(share, State::Done.colors(c).0, faint(c, 0.14), size);
        let ring = cosmic::iced::widget::Stack::new().push(ring).push(container(number).center(Length::Fixed(size)));
        Some(widget::tooltip(ring, text::caption(format!("{} of the last {} came to the end", self.done, many(self.runs, "run"))), widget::tooltip::Position::Top).into())
    }

    fn about(&self) -> String {
        let mut l = vec![if self.site.is_empty() { area(&self.area).to_string() } else { self.site.clone() }];
        l.push(match (self.last, self.ended.as_str()) {
            (0, _) => "Not used yet".into(),
            (_, "running") => "Runs now".into(),
            (t, "finished") => format!("Last run {}: ended with an answer", time::ago(t).to_lowercase()),
            (t, why) => format!("Last run {}: stopped, {why}", time::ago(t).to_lowercase()),
        });
        l.retain(|t| !t.is_empty());
        l.join("  ·  ")
    }
}

/// The area of a workflow in words.
pub fn area(a: &str) -> &str {
    match a {
        "web" => "Web pages",
        "files" => "Files",
        "docs" => "Documents",
        "sheets" => "Tables",
        "email" => "Email",
        "calendar" => "Calendar",
        "other" | "vault" => "Other",
        a => a,
    }
}

/// The kinds that are there, with how many of each.
fn kinds(l: &[Flow]) -> Vec<(&'static str, usize)> {
    let n = |k: &str| l.iter().filter(|f| k == KINDS[0] || f.state().1 == k).count();
    KINDS.into_iter().map(|k| (k, n(k))).filter(|x| x.1 > 0).collect()
}

impl App {
    pub fn view_workflows(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.workflows.len() + self.sites.len() + 5).spacing(s.space_s).push(flow::top(art::tile("workflows", 48.0), "Workflows", "What I learned to do. Ask for one in your own words, or press Run.", None));
        if !self.workflows_problem.is_empty() {
            c = c.push(text::body(format!("The workflows cannot be read: {}", self.workflows_problem)));
        } else if self.workflows.is_empty() {
            c = c.push(flow::empty("workflows", "No workflows yet", "When Claude does something for you, it writes down how. The model on this computer can then do it again.", None));
        }
        let kinds = kinds(&self.workflows);
        // One kind only: nothing to choose.
        let shown = kinds.iter().find(|k| k.0 == self.kind).map_or(KINDS[0], |k| k.0);
        if kinds.len() > 2 {
            let one = |(k, n): (&'static str, usize)| {
                let (name, on) = (format!("{k} ({n})"), k == shown);
                let b = if on { button::standard(name).leading_icon(icon::from_name("object-select-symbolic").size(16)) } else { button::text(name) };
                Element::from(b.on_press(Message::Kind(k)))
            };
            c = c.push(widget::flex_row(kinds.into_iter().map(one).collect()).row_spacing(s.space_xxs).column_spacing(s.space_xxs));
        }
        for f in self.workflows.iter().filter(|f| shown == KINDS[0] || f.state().1 == shown) {
            c = c.push(self.view_flow(f));
        }
        if !self.sites.is_empty() {
            c = c.push(text::heading("Web sites")).push(word("What I learned about forms while I filled them. No value of yours stands here."));
        }
        for (host, what) in &self.sites {
            let head = widget::row::with_capacity(2).align_y(Alignment::Center).spacing(s.space_s).push(art::tile("web", 32.0)).push(text::heading(host).width(Length::Fill)).push(button::text("Remove").name(format!("Remove what I learned about {host}")).on_press(Message::ForgetSite(host.clone())));
            c = c.push(card(container(widget::column::with_capacity(2).spacing(s.space_xs).push(head).push(selectable_text(what).size(12.0))).padding(s.space_s), None));
        }
        c.into()
    }

    fn view_flow<'a>(&'a self, f: &'a Flow) -> Element<'a, Message> {
        let s = theme::spacing();
        let (state, name) = f.state();
        let (paused, right) = (f.state == "paused", f.trouble.is_empty());
        let head = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(art::tile(f.sign(), 40.0)).push(text::heading(&f.title).width(Length::Fill)).push(badge(state, name));
        let mut about = widget::column::with_capacity(4).spacing(s.space_xxs).width(Length::Fill);
        about = if right { about.push(text::body(&f.when)) } else { about.push(text::body(format!("The file is not right, so I do not use it: {}", f.trouble))) };
        about = about.push(word(f.about()));
        if paused && right {
            about = about.push(word("I choose it for no request. The button \"Run\" still works."));
        }
        let share = f.share(56.0).map(|r| widget::column::with_capacity(2).align_x(Alignment::Center).push(r).push(word("% with an answer")));
        let body = widget::row::with_capacity(2).spacing(s.space_m).push(about).push_maybe(share);
        let named = |b: widget::button::TextButton<'a, Message>, word: &str| b.name(format!("{word} {}", f.title));
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        if right {
            buttons.push(named(button::standard("Run").leading_icon(icon::from_name("media-playback-start-symbolic").size(16)), "Run").on_press(Message::Start(start::Say::Open(f.name.clone()))).into());
        }
        if right {
            buttons.push(named(button::text("Use as reference"), "Use as reference:").on_press(Message::Refer(f.name.clone())).into());
        }
        if f.readable {
            buttons.push(named(button::text("Edit"), "Edit").on_press(Message::Edit(Say::Open(f.name.clone()))).into());
        }
        if f.last > 0 {
            buttons.push(named(button::text("Runs"), "Runs of").on_press(Message::Runs(f.name.clone(), f.title.clone())).into());
        }
        if right && paused && self.claude && !f.wrong.is_empty() {
            about_wrong(&mut buttons, f);
        }
        if right {
            buttons.push(if paused { named(button::text("Use it again"), "Use again:").on_press(Message::State(f.name.clone(), "new")) } else { named(button::text("Pause"), "Pause").on_press(Message::State(f.name.clone(), "paused")) }.into());
        }
        buttons.push(named(button::text("Remove"), "Remove").on_press(Message::Forget(f.name.clone())).into());
        let mut c = widget::column::with_capacity(4).spacing(s.space_xs).push(head).push(body);
        if right && paused && self.claude && !f.wrong.is_empty() {
            c = c.push(word(format!("\"Let Claude improve it\" does this request again: {}", f.wrong)));
        }
        card(container(c.push(widget::flex_row(buttons).row_spacing(s.space_xxs).column_spacing(s.space_xs))).padding(s.space_s), None)
    }
}

fn about_wrong<'a>(buttons: &mut Vec<Element<'a, Message>>, f: &'a Flow) {
    buttons.push(claude_button(button::standard("Let Claude improve it").on_press(Message::Improve(f.wrong.clone()))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_shows_only_what_is_there() {
        let f = |state: &str, finished, trouble: &str| Flow { state: state.into(), finished, trouble: trouble.into(), ..Flow::default() };
        let l = [f("new", true, ""), f("checked", true, ""), f("new", false, ""), f("paused", false, ""), f("new", true, "no title")];
        assert_eq!(kinds(&l), [("All", 5), ("New", 1), ("Checked", 1), ("Not finished", 1), ("Paused", 1), ("Not right", 1)]);
        assert_eq!(kinds(&l[..1]), [("All", 1), ("New", 1)]);
        assert_eq!(Flow { site: "a.example".into(), ..Flow::default() }.about(), "a.example  ·  Not used yet");
    }
}
