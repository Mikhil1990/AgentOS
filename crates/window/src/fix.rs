//! A run that waits because it is stuck, or because the user paused it: what should happen now (part 4 of
//! docs/ui-plan.md). A text that is typed here allows nothing: every change still asks.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, container, text, text_editor};

use crate::process::{State, card, word};
use crate::request::{Card, Entry};
use crate::{App, Message, art, edit, flow, short};
use cosmic::app::Task;

/// The cards of such a run.
pub const STUCK: &str = "stuck";
pub const PAUSED: &str = "paused";

/// How the user lets it go on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// With the text that is typed.
    Told,
    Claude,
    Myself,
}

impl How {
    /// As the service names it.
    pub fn word(self) -> &'static str {
        match self {
            How::Told => "told",
            How::Claude => "claude",
            How::Myself => "myself",
        }
    }
}

/// What the user said to a run that then went on well, before it is saved for the next runs.
pub struct Keep {
    /// Its number in the run.
    n: i64,
    /// The page that was open then; `None` = the workflow does not know it.
    page: Option<edit::ShownPage>,
    from: edit::Shown,
    text: Typed,
    /// It is for that page only.
    here: bool,
    /// The instruction of the workflow that it replaces, from 1. 0 = none.
    instead: usize,
    problem: String,
    busy: bool,
}

impl Keep {
    pub fn new(n: i64, mark: &str, said: &str, from: edit::Shown) -> Keep {
        let page = from.pages.iter().find(|p| p.mark == mark && !mark.is_empty()).cloned();
        Keep { n, here: page.is_some(), page, from, text: Typed::with_text(said), instead: 0, problem: String::new(), busy: false }
    }
    fn full(&self) -> bool {
        self.from.own.len() >= edit::MAX_OWN
    }
    /// It has a text that is not too long, and a place.
    fn ready(&self) -> bool {
        fits(&self.text) && !self.busy && (self.here || !self.full() || self.instead > 0)
    }
}

#[derive(Clone, Debug)]
pub enum Rem {
    /// The workflow for what was said under this number.
    Read(i64, Result<String, String>),
    Text(text_editor::Action),
    Here(bool),
    Instead(usize),
    Save,
    No,
    /// Whether it was to be saved, and what came of it.
    Done(bool, Result<(i64, Vec<(String, String)>), String>),
}

fn fits(t: &Typed) -> bool {
    (1..=edit::MAX_TEXT).contains(&t.text().trim().chars().count())
}

/// What goes to Anthropic, said at the button, because the click is the yes to it.
const CLAUDE_GETS: &str = "Your click sends your request, the workflow and your instructions to Anthropic. The steps so far and the text of the page go there only after you say yes to each.";

/// One way to go on: its sign, what it means, and its button.
fn way<'a>(sign: Element<'a, Message>, title: &'a str, about: &'a str, b: Element<'a, Message>, narrow: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    let words = widget::column::with_capacity(3).spacing(s.space_xxxs).width(Length::Fill).push(text::heading(title)).push(word(about));
    let row = widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(sign);
    // A narrow window has no room beside the words.
    let row = if narrow { row.push(words.push(container(b).padding([s.space_xxs, 0, 0, 0]))) } else { row.push(words).push(b) };
    container(row).padding(s.space_xs).width(Length::Fill).class(flow::ground()).into()
}

impl App {
    pub fn view_fix<'a>(&'a self, i: usize, e: &'a Entry, card_of: &'a Card) -> Element<'a, Message> {
        let s = theme::spacing();
        let narrow = self.core.is_condensed();
        let pages = e.run.as_ref().is_some_and(|r| r.steps.iter().any(|s| !s.page.is_empty()));
        let title = if card_of.kind == PAUSED { "Paused. How should it go on?" } else { "It is stuck. How should it go on?" };
        let waits = if pages { "It waits for you, and its page stays open in the browser." } else { "It waits for you." };
        // The Process tab has the reason above this card.
        let why = card_of.questions.first().filter(|_| card_of.kind == STUCK && !e.process).map(|q| if q.text.trim().is_empty() { q.options.join(", ") } else { q.text.clone() });
        let head = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(widget::column::with_capacity(3).spacing(s.space_xxxs).width(Length::Fill).push(text::title4(title)).push(word(waits)).push_maybe(why.map(|t| widget::selectable_text(short(&t, 400)).size(14.0)))).push_maybe(e.id.map(|id| button::text("Stop").on_press(Message::Stop(id))));

        let typed = fits(&e.tell);
        let field = edit::lines(&e.tell, "Such as: write the start date as day/month/year", edit::MAX_TEXT, move |a| Message::Tell(i, a), Message::Next);
        let go = button::suggested("Tell it what to do").on_press_maybe(typed.then_some(Message::Fix(i, How::Told)));
        let foot = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(container(word("It does not replace a yes: it still asks before it sends anything.")).width(Length::Fill)).push(go);
        let tell = widget::column::with_capacity(3).spacing(s.space_xs).push(edit::labelled("What should it do differently?", field)).push(foot);

        let mine = button::standard("I did it myself, go on").on_press(Message::Fix(i, How::Myself)).into();
        let mine = way(art::step("page.click", 32.0), "Do it yourself", if pages { "Do this part in the browser window, then press the button. It reads the page again before it does anything." } else { "Do this part, then press the button. It looks again before it does anything." }, mine, narrow);
        // Without Claude in the settings there is no such way, and Claude does not take over from itself.
        let claude = (self.claude && !e.claude).then(|| way(art::tile("claude_logs", 32.0), if pages { "Claude does this page" } else { "Claude does the rest" }, CLAUDE_GETS, button::standard("Let Claude do this part").on_press(Message::Fix(i, How::Claude)).into(), narrow));

        let c = widget::column::with_capacity(6).spacing(s.space_s).push(head).push(tell).push_maybe(claude).push(mine).push_maybe(e.problem.as_ref().map(text::caption));
        card(container(c).padding(s.space_s), Some(State::Waits))
    }

    /// A request that is over and can go on, with words about what to do.
    pub fn view_continue<'a>(&'a self, i: usize, e: &'a Entry) -> Option<Element<'a, Message>> {
        if e.stopped.is_empty() {
            return None;
        }
        let s = theme::spacing();
        let field = edit::lines(&e.tell, "Such as: write the start date as day/month/year", edit::MAX_TEXT, move |a| Message::Tell(i, a), Message::Next);
        let ok = e.tell.text().trim().is_empty() || fits(&e.tell);
        let about = if e.claude { "You can leave it empty. Your text goes to Anthropic with the request. It does not replace a yes." } else { "You can leave it empty. It does not replace a yes: it still asks before it sends anything." };
        let foot = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(container(word(about)).width(Length::Fill)).push(button::suggested("Continue").on_press_maybe(ok.then_some(Message::Continue(i))));
        let c = widget::column::with_capacity(3).spacing(s.space_s).push(text::body(&e.stopped)).push(edit::labelled("What should it do differently?", field)).push(foot);
        Some(card(container(c).padding(s.space_s), None))
    }

    /// The run went on well after the user helped: is that for the next runs too?
    pub fn view_keep<'a>(&'a self, i: usize, e: &'a Entry) -> Option<Element<'a, Message>> {
        let s = theme::spacing();
        let Some(k) = &e.keep else {
            return (!e.kept.is_empty()).then(|| text::caption(&e.kept).into());
        };
        let say = move |m| Message::Rem(i, m);
        let name = if k.from.title.is_empty() { &k.from.name } else { &k.from.title };
        let head = widget::column::with_capacity(2).spacing(s.space_xxxs).push(text::title4("Remember this for next time?")).push(word("You helped this run. You can change the text before it is saved."));
        let field = edit::lines(&k.text, "What should it do on the next run?", edit::MAX_TEXT, move |a| say(Rem::Text(a)), Message::Next);
        let mut place = widget::column::with_capacity(8).spacing(s.space_xxs);
        if let Some(p) = &k.page {
            place = place.push(edit::choice(format!("Only for the page \"{}\"", p.heading), k.here, say(Rem::Here(true))));
        }
        place = place.push(edit::choice(format!("For the whole workflow \"{name}\""), !k.here, say(Rem::Here(false))));
        if k.here && let Some(p) = k.page.as_ref().filter(|p| !p.text.trim().is_empty()) {
            place = place.push(word(format!("This page has an instruction already, and this one takes its place: {}", p.text)));
        }
        if !k.here && k.full() {
            place = place.push(word(format!("This workflow has {} instructions, and there is no room for more. Which one should it replace?", k.from.own.len())));
            for (n, t) in k.from.own.iter().enumerate() {
                place = place.push(edit::choice(short(t, 90), k.instead == n + 1, say(Rem::Instead(n + 1))));
            }
        }
        let foot = widget::row::with_capacity(3)
            .spacing(s.space_s)
            .align_y(Alignment::Center)
            .push(container(word("It makes a new version of the workflow. It never replaces a yes.")).width(Length::Fill))
            .push(button::text("No").on_press_maybe((!k.busy).then(|| say(Rem::No))))
            .push(button::suggested("Remember").on_press_maybe(k.ready().then(|| say(Rem::Save))));
        let c = widget::column::with_capacity(5).spacing(s.space_s).push(head).push(edit::labelled("Instruction", field)).push(edit::labelled("Where", place)).push_maybe((!k.problem.is_empty()).then(|| text::body(&k.problem))).push(foot);
        Some(card(container(c).padding(s.space_s), None))
    }

    /// Reads the workflow when a run that ended well has something to remember.
    pub fn offer(&mut self, i: usize) -> Task<Message> {
        let e = &mut self.entries[i];
        let Some(r) = e.run.as_ref().filter(|r| r.kind == "reply" && r.stuck.is_none() && e.end.is_some()) else { return Task::none() };
        let Some(c) = r.corrections.iter().find(|c| c.kind == "told" && !c.kept) else { return Task::none() };
        if r.workflow.is_empty() {
            e.kept = "This run used no saved workflow, so there is no place to remember what you said.".into();
            return Task::none();
        }
        // What is typed there stays.
        if e.keep.as_ref().is_some_and(|k| k.n == c.n) {
            return Task::none();
        }
        let (n, name) = (c.n, r.workflow.clone());
        self.call(move |a| async move { a.workflow(&name).await }, move |r| Message::Rem(i, Rem::Read(n, r)))
    }

    pub fn on_rem(&mut self, i: usize, m: Rem) -> Task<Message> {
        let e = &mut self.entries[i];
        let save = matches!(m, Rem::Save);
        match (m, &mut e.keep) {
            (Rem::Read(n, r), keep) => {
                let c = e.run.as_ref().and_then(|r| r.corrections.iter().find(|c| c.n == n && c.kind == "told" && !c.kept));
                match (r.and_then(|t| serde_json::from_str::<edit::Shown>(&t).map_err(|e| e.to_string())), c) {
                    (Ok(w), Some(c)) => match keep {
                        // After a conflict: the newest version, with the text and the place of the user.
                        Some(k) if k.n == n => {
                            let new = Keep::new(n, &c.mark, "", w);
                            (k.here, k.instead, k.page, k.from) = (k.here && new.page.is_some(), 0, new.page, new.from);
                        }
                        _ => *keep = Some(Keep::new(n, &c.mark, &c.said, w)),
                    },
                    (Err(why), _) => e.kept = format!("What you said cannot be remembered: the workflow cannot be read. {why}"),
                    _ => {}
                }
            }
            (Rem::Text(a), Some(k)) => k.text.perform(a),
            (Rem::Here(on), Some(k)) => k.here = on,
            (Rem::Instead(n), Some(k)) => k.instead = n,
            (Rem::Save | Rem::No, Some(k)) if !k.busy => {
                let Some(id) = e.id else { return Task::none() };
                (k.busy, k.problem) = (true, String::new());
                let page = k.page.as_ref().filter(|_| k.here).map(|p| p.mark.clone()).unwrap_or_default();
                let instead = if !k.here && k.full() { k.instead as u32 } else { 0 };
                let (n, base, text) = (k.n, k.from.version, k.text.text().trim().to_string());
                return self.call(move |a| async move { a.remember(id, n, save, base, &page, instead, &text).await }, move |r| Message::Rem(i, Rem::Done(save, r)));
            }
            (Rem::Done(saved, r), Some(k)) => {
                k.busy = false;
                match r {
                    Ok((version, faults)) if faults.is_empty() => {
                        e.kept = if saved { format!("Saved in version {version} of \"{}\". The next run reads it.", if k.from.title.is_empty() { &k.from.name } else { &k.from.title }) } else { String::new() };
                        let n = k.n;
                        e.keep = None;
                        if let Some(c) = e.run.as_mut().and_then(|r| r.corrections.iter_mut().find(|c| c.n == n)) {
                            c.kept = true;
                        }
                        // There may be one more.
                        return Task::batch([self.offer(i), self.read_flows()]);
                    }
                    Ok((_, faults)) => {
                        k.problem = faults.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join(" ");
                        // Changed by somebody else meanwhile: read it again, so that the next click saves.
                        if faults.iter().any(|f| f.0 == "version") {
                            let (n, name) = (k.n, k.from.name.clone());
                            return self.call(move |a| async move { a.workflow(&name).await }, move |r| Message::Rem(i, Rem::Read(n, r)));
                        }
                    }
                    Err(why) => k.problem = format!("It was not saved: {why}"),
                }
            }
            _ => {}
        }
        Task::none()
    }
}

pub type Typed = text_editor::Content<cosmic::Renderer>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_needs_a_text_and_a_place() {
        let shown = |own: usize| edit::Shown { own: vec!["Rule".into(); own], pages: vec![edit::ShownPage { mark: "a1".into(), heading: "One".into(), ..Default::default() }], ..Default::default() };
        let mut k = Keep::new(1, "a1", "Write the day first.", shown(5));
        assert!(k.here && k.ready(), "the page has room");
        k.here = false;
        assert!(k.full() && !k.ready(), "which one is replaced?");
        k.instead = 2;
        assert!(k.ready());
        k.busy = true;
        assert!(!k.ready());
        assert!(!Keep::new(1, "b2", "x", shown(0)).here && !Keep::new(1, "", "x", shown(0)).here, "an unknown page has no place");
        assert!(!Keep::new(1, "a1", " ", shown(0)).ready() && !Keep::new(1, "a1", &"é".repeat(edit::MAX_TEXT + 1), shown(0)).ready());
    }

    #[test]
    fn a_card_of_a_stuck_run_is_no_question() {
        for (kind, held) in [(STUCK, true), (PAUSED, true), ("claude", false), ("saved", false)] {
            assert_eq!(Card::new(kind.into(), vec![(String::new(), vec!["out of steps".into()])]).held(), held);
        }
    }
}
