//! The form that starts a workflow (part 3 of docs/ui-plan.md): its values and answers, and who does it. What is
//! typed stays here until the run is in the queue.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, container, icon, text, text_input};

use crate::edit::{Shown, ShownAsk, choice, labelled, part};
use crate::process::{badge, chip, word};
use crate::{App, Message, Page, Task, edit};

pub struct Start {
    from: Shown,
    /// Name, what it is, and the value.
    inputs: Vec<(String, String, String)>,
    answers: Vec<(ShownAsk, String)>,
    /// The answer was typed, so it stands in the field also when it is the same as a choice.
    typed: Vec<bool>,
    claude: bool,
    pub sending: bool,
    problem: String,
}

#[derive(Clone, Debug)]
pub enum Say {
    Open(String),
    Read(Result<String, String>),
    Input(usize, String),
    Answer(usize, String),
    Pick(usize, String),
    /// Claude does it, or the model on this computer.
    Who(bool),
    Go,
    /// The number of the request and its text.
    Sent(Result<(i64, String), String>),
}

fn say(s: Say) -> Message {
    Message::Start(s)
}

type Pairs = Vec<(String, String)>;

impl Start {
    pub fn new(from: Shown) -> Start {
        let inputs = from.inputs.iter().map(|(n, about)| (n.clone(), about.clone(), String::new())).collect();
        let answers = from.asks.iter().map(|a| (a.clone(), a.answer.clone())).collect();
        let typed = from.asks.iter().map(|a| !a.options.contains(&a.answer)).collect();
        Start { inputs, answers, typed, claude: false, sending: false, problem: String::new(), from }
    }

    fn answer(&mut self, i: usize, t: String, typed: bool) {
        if let (Some(a), Some(x)) = (self.answers.get_mut(i), self.typed.get_mut(i)) {
            (a.1, *x) = (t, typed);
        }
    }

    fn ready(&self) -> bool {
        !self.sending && (self.inputs.is_empty() || self.inputs.iter().any(|i| !i.2.trim().is_empty()))
    }

    /// The values, and the answers that the service does not know already.
    fn values(&self) -> (Pairs, Pairs) {
        let inputs = self.inputs.iter().map(|(n, _, v)| (n.clone(), v.trim().to_string())).collect();
        // An empty one in place of a saved answer: this time I want to be asked.
        let own = |(a, v): &&(ShownAsk, String)| a.key.is_empty() && !a.secret && (!v.trim().is_empty() || !a.answer.is_empty());
        (inputs, self.answers.iter().filter(own).map(|(a, v)| (a.name.clone(), v.trim().to_string())).collect())
    }
}

/// `web_address` as a person writes it.
fn words(name: &str) -> String {
    let t = name.replace('_', " ");
    let mut c = t.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

impl App {
    pub fn on_start(&mut self, s: Say) -> Task<Message> {
        match s {
            Say::Open(name) => {
                (self.start, self.start_problem) = (None, String::new());
                let read = self.call(move |a| async move { a.workflow(&name).await }, |r| say(Say::Read(r)));
                return Task::batch([self.go(Page::Start), read]);
            }
            Say::Read(r) => match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                Ok(w) => self.start = Some(Start::new(w)),
                Err(why) => self.start_problem = why,
            },
            Say::Sent(Ok((id, text))) => {
                let claude = self.start.take().is_some_and(|s| s.claude);
                let i = match self.entries.iter().position(|e| e.id == Some(id)) {
                    Some(i) => i,
                    None => self.add(Some(id), text),
                };
                self.entries[i].claude = claude;
                let early: Vec<_> = std::mem::take(&mut self.early).into_iter().map(|u| self.on_service(u)).collect();
                return Task::batch([Task::batch(early), self.go(Page::Request(i))]);
            }
            s => {
                let Some(f) = &mut self.start else { return Task::none() };
                match s {
                    // The form may have been read again since the click.
                    Say::Input(i, t) => f.inputs.iter_mut().skip(i).take(1).for_each(|x| x.2.clone_from(&t)),
                    Say::Answer(i, t) => f.answer(i, t, true),
                    Say::Pick(i, t) => f.answer(i, t, false),
                    Say::Who(claude) => f.claude = claude,
                    Say::Go if f.ready() => {
                        (f.sending, f.problem) = (true, String::new());
                        let (name, claude, (inputs, answers)) = (f.from.name.clone(), f.claude, f.values());
                        return self.call(move |a| async move { a.run_workflow(&name, claude, inputs, answers).await }, |r| say(Say::Sent(r)));
                    }
                    Say::Sent(Err(why)) => (f.sending, f.problem) = (false, why),
                    _ => {}
                }
            }
        }
        Task::none()
    }

    pub fn view_start(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let back = button::text("Workflows").leading_icon(icon::from_name("go-previous-symbolic").size(16)).on_press(Message::Go(Page::Workflows));
        let c = widget::column::with_capacity(6).spacing(s.space_s).push(back);
        let Some(f) = &self.start else {
            return c.push(text::body(if self.start_problem.is_empty() { "Reading the workflow".into() } else { format!("The workflow cannot be read: {}", self.start_problem) })).into();
        };
        let (state, name) = edit::state_of(&f.from.state, f.from.finished);
        let about = format!("{}  ·  Version {}", if f.from.site.is_empty() { crate::flows::area(&f.from.area) } else { &f.from.site }, f.from.version);
        let title = widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::title4(format!("Run \"{}\"", f.from.title))).push(word(about));
        let c = c.push(widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(title).push(badge(state, name)));
        c.push_maybe((!f.inputs.is_empty()).then(|| f.view_inputs())).push_maybe((!f.answers.is_empty()).then(|| f.view_answers())).push(f.view_who(self.claude)).into()
    }

    /// Below the form: what is wrong, and the button.
    pub fn view_start_box(&self) -> Option<Element<'_, Message>> {
        let s = theme::spacing();
        let f = self.start.as_ref()?;
        let what = match () {
            _ if !f.problem.is_empty() => format!("It did not start: {}", f.problem),
            _ if f.sending => "Starting".into(),
            _ if !f.ready() => "Write first what it is for.".into(),
            _ if f.claude => "The click sends the texts named above to Anthropic.".into(),
            _ => "Before I send or change something, I ask you.".into(),
        };
        let mark = (!f.problem.is_empty()).then(|| icon::from_name("dialog-warning-symbolic").size(16).icon());
        let go = button::suggested(if f.claude { "Run with Claude" } else { "Run" }).on_press_maybe(f.ready().then(|| say(Say::Go)));
        let row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push_maybe(mark).push(text::body(what).width(Length::Fill)).push(go);
        Some(container(row).width(Length::Fill).max_width(crate::WIDTH).into())
    }
}

impl Start {
    fn view_inputs(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.inputs.len()).spacing(s.space_s);
        for (i, (name, about, value)) in self.inputs.iter().enumerate() {
            let form = !self.from.site.is_empty();
            let hint = if form { format!("https://{}/ and the rest of the address", self.from.site) } else { String::new() };
            let field = text_input(hint, value).on_input(move |t| say(Say::Input(i, t))).on_submit(|_| say(Say::Go)).width(Length::Fill);
            let about = if form { "The page where the form begins. It is opened as you write it." } else { about };
            c = c.push(labelled(words(name), widget::column::with_capacity(2).spacing(s.space_xxxs).push(field).push(word(about))));
        }
        part("For this run", "", None, c.into())
    }

    fn view_answers(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.answers.len() * 2).spacing(s.space_s);
        for (i, (a, value)) in self.answers.iter().enumerate() {
            if i > 0 {
                c = c.push(widget::divider::horizontal::light());
            }
            let q = widget::column::with_capacity(4).spacing(s.space_xs).push(text::body(&a.question));
            if !a.key.is_empty() {
                // Of a secret value only the key is known here.
                let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(chip(format!("My data: {}", a.key.replace('_', " "))));
                c = c.push(q.push(row.push(word(if a.secret { "A secret value: it goes only into its field." } else { "The saved value is used." }))));
                continue;
            }
            if a.secret {
                c = c.push(q.push(word("A secret value: I ask for it when its field is there.")));
                continue;
            }
            let pick = |o: &'_ String| {
                let on = value.trim() == o;
                let b = if on { button::standard(o.clone()).leading_icon(icon::from_name("object-select-symbolic").size(16)) } else { button::standard(o.clone()) };
                Element::from(b.on_press(say(Say::Pick(i, o.clone()))))
            };
            let options: Vec<_> = a.options.iter().map(pick).collect();
            let field = text_input(if a.options.is_empty() { "Your answer" } else { "Another answer" }, if self.typed[i] { value.as_str() } else { "" }).on_input(move |t| say(Say::Answer(i, t))).width(Length::Fill);
            let note = match () {
                _ if value.trim().is_empty() => Some("Left open: I ask you when it is needed."),
                _ if !a.answer.is_empty() && value.trim() == a.answer => Some("Your saved answer. A change here is only for this run."),
                _ => None,
            };
            c = c.push(q.push_maybe((!options.is_empty()).then(|| widget::flex_row(options).row_spacing(s.space_xxs).column_spacing(s.space_xs))).push(field).push_maybe(note.map(word)));
        }
        part("Questions", "What you answer now does not stop the run later.", None, c.into())
    }

    fn view_who(&self, can: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let one = |name: &'static str, claude: bool, about: &'static str| {
            let r = choice(name, self.claude == claude, say(Say::Who(claude)));
            widget::column::with_capacity(2).spacing(2).push(r).push(container(word(about)).padding([0, 0, 0, s.space_l]))
        };
        let mut c = widget::column::with_capacity(2).spacing(s.space_s).push(one("On this computer", false, "The local model does it. Nothing goes to Anthropic."));
        if can {
            c = c.push(one("With Claude", true, "The texts of this workflow, your instructions, and what you write here go to Anthropic. Text from your files, your mail and pages where you may be signed in goes there only after you said yes to it. Claude does not rewrite the workflow."));
        }
        part("Who does it", "", None, c.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_service_does_not_know_is_sent() {
        let ask = |name: &str, answer: &str, key: &str, secret| ShownAsk { name: name.into(), answer: answer.into(), key: key.into(), secret, ..ShownAsk::default() };
        let mut f = Start::new(Shown { inputs: vec![("web_address".into(), "x".into())], asks: vec![ask("a", "", "", false), ask("b", "Web site", "", false), ask("c", "", "city", false), ask("d", "", "", true), ask("e", "Yes", "", false)], ..Shown::default() });
        assert!(!f.ready() && words("web_address") == "Web address");
        f.inputs[0].2 = " https://a.example/ ".into();
        f.answers[4].1 = " ".into();
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(f.values(), (vec![s("web_address", "https://a.example/")], vec![s("b", "Web site"), s("e", "")]));
        assert!(f.ready());
        // A choice shows its mark and leaves the field empty; the same word typed stays in the field.
        f.answer(0, "Yes".into(), false);
        assert!(!f.typed[0] && f.answers[0].1 == "Yes");
        f.answer(0, "Yes".into(), true);
        f.answer(9, "x".into(), true);
        assert!(f.typed[0]);
        f.sending = true;
        assert!(!f.ready(), "only once");
    }
}
