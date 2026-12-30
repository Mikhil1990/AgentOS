//! "Let Claude edit this": the owner writes what should be different in a workflow. This view stands in place of
//! the tabs of the editor (`edit.rs`), with all of the workflow that goes to Claude below the field.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, container, text};

use crate::Message;
use serde::Deserialize;

use crate::edit::{Edit, Field, MAX_REQUEST, MAX_TEXT, Say, Shown, Text, area, labelled, part, difference, plain, say, wrong};
use crate::process::{chip, word};

/// So many questions Claude may ask about one request, as in the service.
const MAX_QUESTIONS: usize = 2;

#[derive(Default)]
pub struct Wish {
    /// The view is shown.
    pub open: bool,
    /// What the owner wrote.
    pub text: Text,
    /// What Claude asked about it until now, each with the answer.
    pub said: Vec<(String, String)>,
    /// The answer to the question that is open.
    pub answer: Text,
    /// Claude works on it: the text may not change now.
    pub waits: bool,
    pub reply: Option<Reply>,
    /// Why there is no answer.
    pub problem: String,
}

/// The answer of Claude as the service gives it (`rewrite::Reply`): a question, or what would be different.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Reply {
    pub question: String,
    pub why: String,
    /// What it is, how it was, how it would be.
    pub changes: Vec<(String, String, String)>,
    /// Parts of the owner that Claude wanted to change, and that stay.
    pub kept: Vec<String>,
    /// All steps as they would be; empty = they stay.
    pub steps: Vec<String>,
    /// To accept it; 0 = there is nothing to accept.
    pub proposal: i64,
}

impl Wish {
    pub fn is_empty(&self) -> bool {
        plain(&self.text).is_empty()
    }

    pub fn ready(&self) -> bool {
        !self.waits && (1..=self.max()).contains(&plain(self.typed()).chars().count())
    }

    /// The question that waits for an answer.
    fn question(&self) -> Option<&str> {
        self.reply.as_ref().map(|r| r.question.as_str()).filter(|q| !q.is_empty())
    }

    /// What the owner writes now: the answer, or the request.
    fn typed(&self) -> &Text {
        if self.question().is_some() { &self.answer } else { &self.text }
    }

    /// So long may it be: an answer is much shorter than a request.
    fn max(&self) -> usize {
        if self.question().is_some() { MAX_TEXT } else { MAX_REQUEST }
    }

    /// The answers belong to this request, so it stays as it is until the owner starts again.
    fn fixed(&self) -> bool {
        self.question().is_some() || !self.said.is_empty()
    }

    /// From now on it waits for Claude. Returns what goes there: the request, the questions and the answers. They
    /// stay here until there is a proposal, so that nothing is typed twice when it fails.
    pub fn send(&mut self) -> (String, Vec<(String, String)>) {
        if let Some(q) = self.question().map(String::from) {
            self.said.push((q, plain(&self.answer)));
            self.answer = Text::new();
        }
        (self.waits, self.reply, self.problem) = (true, None, String::new());
        (plain(&self.text), self.said.clone())
    }

    /// Only the request is left.
    pub fn restart(&mut self) {
        *self = Wish { open: self.open, text: std::mem::take(&mut self.text), ..Wish::default() };
    }

    /// The number of the proposal that waits for a yes.
    pub fn proposal(&self) -> Option<i64> {
        self.reply.as_ref().map(|r| r.proposal).filter(|n| *n > 0)
    }

    pub fn answered(&mut self, r: Result<String, String>) {
        // It was stopped, and this window does not wait for it any more.
        if !std::mem::take(&mut self.waits) {
            return;
        }
        match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
            Ok(r) => {
                self.reply = Some(r);
                // It gave up or has nothing to change. The next request is a new one.
                if self.question().is_none() && self.proposal().is_none() {
                    self.said.clear();
                }
            }
            Err(why) => self.problem = format!("There is no answer: {why}"),
        }
    }
}

/// The name of a part of the owner, as the editor calls it.
fn called(part: &str) -> &str {
    match part {
        "when" => "when to use it",
        "asks" => "the questions",
        "own" => "your rules",
        "pages" => "your instructions for the pages",
        "title" => "the title",
        "examples" => "the examples",
        p => p,
    }
}

impl Reply {
    /// Its heading and its lines.
    fn says(&self) -> (&'static str, Vec<String>) {
        if !self.question.is_empty() {
            return ("Claude asks you", vec![self.question.clone()]);
        }
        let mut l = vec![self.why.clone()];
        if !self.kept.is_empty() {
            l.push(format!("You wrote this yourself, so it stays as it is: {}. To change it too, name it in your request.", self.kept.iter().map(|k| called(k)).collect::<Vec<_>>().join(", ")));
        }
        (if self.changes.is_empty() { "Claude changed nothing" } else { "Claude has a proposal" }, l)
    }

    /// `asked`: so many questions were answered before. `answer`: the field for this one.
    fn view<'a>(&'a self, asked: usize, answer: &'a Text) -> Element<'a, Message> {
        let (title, lines) = self.says();
        let about = match () {
            _ if !self.question.is_empty() && asked + 1 >= MAX_QUESTIONS => "This is the last question about this request.",
            _ if !self.question.is_empty() => "It may ask one more question after this.",
            _ if self.changes.is_empty() => "",
            _ => "Nothing is saved until you accept it.",
        };
        let s = theme::spacing();
        let all = |l: Vec<String>| l.into_iter().map(|t| Element::from(text::body(t).width(Length::Fill))).collect::<Vec<_>>();
        let steps = (!self.steps.is_empty()).then(|| labelled("All steps after the change", widget::column::with_children(all(self.steps.clone())).spacing(s.space_xxxs)));
        let c = widget::column::with_children(all(lines)).spacing(s.space_s).push_maybe((!self.changes.is_empty()).then(|| difference(&self.changes))).push_maybe(steps);
        let c = c.push_maybe((!self.question.is_empty()).then(|| labelled("Your answer", area(Field::WishAnswer, answer, ""))));
        part(title, about, None, c.into())
    }
}

/// A part of the workflow as Claude gets it.
#[derive(Debug, PartialEq)]
struct Goes {
    name: &'static str,
    /// The owner wrote it, so Claude leaves it as it is.
    yours: bool,
    lines: Vec<String>,
}

/// All that Claude gets of a workflow. A saved answer is a value of the owner: only that there is one is said.
fn goes(w: &Shown) -> Vec<Goes> {
    let line = |t: &String| vec![t.clone()];
    let ask = |a: &crate::edit::ShownAsk| {
        let options = if a.options.is_empty() { String::new() } else { format!(" ({})", a.options.join(" | ")) };
        format!("<{}>: {}{options}{}", a.name, a.question, if a.answer.is_empty() { "" } else { " [has a saved answer, which stays on this computer]" })
    };
    let step = |(i, s): (usize, &crate::edit::Step)| {
        let args: String = s.args.iter().map(|(k, v)| format!(" {k}=\"{v}\"")).collect();
        format!("{}. {}{args}{}", i + 1, s.action, if s.note.is_empty() { String::new() } else { format!(" - {}", s.note) })
    };
    let page = |(i, p): (usize, &crate::edit::ShownPage)| {
        let name = if p.heading.is_empty() { "a page without a name" } else { &p.heading };
        format!("{}. {name}{}", i + 1, if p.text.is_empty() { String::new() } else { format!(" - your instruction: {}", p.text) })
    };
    let l = [
        ("Title", "title", line(&w.title)),
        ("When to use it", "when", line(&w.when)),
        ("Examples", "examples", w.examples.clone()),
        ("What a request must say", "", w.inputs.iter().map(|(n, about)| format!("<{n}>: {about}")).collect()),
        ("Questions before the start", "asks", w.asks.iter().map(ask).collect()),
        ("Steps", "", w.steps.iter().enumerate().map(step).collect()),
        ("Pages of the form", "", w.pages.iter().enumerate().map(page).collect()),
        ("Check of the answer", "", line(&w.check)),
        ("What can go wrong", "", w.problems.clone()),
        // Always the owner's, also when `yours` does not name them.
        ("Your rules", "own", w.own.clone()),
    ];
    let one = |(name, key, lines): (&'static str, &str, Vec<String>)| Goes { name, yours: key == "own" || w.yours.iter().any(|y| y == key), lines: lines.into_iter().filter(|t| !t.is_empty()).collect() };
    l.into_iter().map(one).filter(|g| !g.lines.is_empty()).collect()
}

impl Edit {
    pub fn view_wish(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let form = !self.from.site.is_empty();
        let hint = if form { "Such as: ask me for the city before the start" } else { "Such as: make the address optional, and search for the page first" };
        let w = &self.wish;
        let field = if w.fixed() { text::body(plain(&w.text)).width(Length::Fill).into() } else { area(Field::Wish, &w.text, hint) };
        let about = if form { "Claude can change the texts and the questions. The steps of a form are fixed: I learn its pages while I fill them in." } else { "Claude can change the steps, the questions and the texts. You see each change before it is saved." };
        let close = button::text("Close").name("Close the request to Claude").on_press(say(Say::Wish(false)));
        let request = part("Let Claude edit this", about, Some(close.into()), labelled("What should be different?", field));

        let mut l = widget::column::with_capacity(10).spacing(s.space_s);
        for g in goes(&self.from) {
            let head = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(text::caption_heading(g.name)).push_maybe(g.yours.then(|| chip("You wrote this".into())));
            let lines = g.lines.into_iter().map(|t| Element::from(text::body(t).width(Length::Fill)));
            l = l.push(widget::column::with_capacity(8).spacing(s.space_xxxs).push(head).extend(lines));
        }
        let sent = part("What Claude gets", "The saved text of this workflow, your request and your answers, nothing else. What you wrote yourself stays as it is, unless your request names it.", None, l.into());
        let said = (!w.said.is_empty()).then(|| {
            let l = w.said.iter().map(|(q, a)| labelled(q.as_str(), text::body(a.as_str()).width(Length::Fill)));
            part("Your answers", "They go to Claude together with your request.", None, widget::column::with_children(l.collect::<Vec<_>>()).spacing(s.space_s).into())
        });
        let reply = w.reply.as_ref().map(|r| r.view(w.said.len(), &w.answer));
        widget::column::with_capacity(4).spacing(s.space_s).push(request).push_maybe(said).push_maybe(reply).push(sent).into()
    }

    /// Below that view, in place of the button that saves.
    pub fn view_wish_box(&self) -> Element<'_, Message> {
        let w = &self.wish;
        let asks = w.question().is_some();
        let what: Element<'_, Message> = match plain(w.typed()).chars().count() {
            _ if self.saving => text::body("Saving").into(),
            _ if w.waits => text::body("Claude works on it. This can take a few minutes.").into(),
            _ if !w.problem.is_empty() => wrong(w.problem.clone()),
            _ if w.proposal().is_some() => text::body("Should I save what Claude proposes?").into(),
            0 if asks => text::body("Write your answer first.").into(),
            0 => text::body("Write first what should be different.").into(),
            n if n > w.max() && asks => text::body("Your answer is too long.").into(),
            n if n > w.max() => text::body("Your request is too long.").into(),
            _ if w.fixed() => word("The click sends your request, your answers and the texts shown above to Anthropic."),
            _ => word("The click sends your request and the texts shown above to Anthropic."),
        };
        let mut no = None;
        let go = match () {
            _ if w.waits => button::standard("Stop").name("Stop Claude").on_press(say(Say::StopClaude)),
            _ if w.proposal().is_some() => {
                no = Some(button::standard("Reject").name("Reject the proposal of Claude").on_press_maybe((!self.saving).then(|| say(Say::Reject))));
                button::suggested("Accept").name("Accept the proposal of Claude and save it").on_press_maybe((!self.saving).then(|| say(Say::Accept)))
            }
            _ if w.fixed() => {
                no = Some(button::standard("Start again").name("Drop the questions and answers, and change the request").on_press_maybe((!self.saving).then(|| say(Say::Reject))));
                button::suggested(if asks { "Send answer" } else { "Ask again" }).on_press_maybe((w.ready() && !self.saving).then(|| say(Say::AskClaude)))
            }
            _ => button::suggested("Ask Claude").on_press_maybe((w.ready() && !self.saving).then(|| say(Say::AskClaude))),
        };
        let row = widget::row::with_capacity(3).spacing(theme::spacing().space_xs).align_y(Alignment::Center).push(container(what).width(Length::Fill)).push_maybe(no).push(go);
        container(row).width(Length::Fill).max_width(crate::WIDTH).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{ShownAsk, ShownPage, Step};

    #[test]
    fn claude_gets_all_but_the_saved_answers() {
        let ask = |name: &str, answer: &str| ShownAsk { name: name.into(), question: "Which city?".into(), options: vec!["A".into(), "B".into()], answer: answer.into(), ..ShownAsk::default() };
        let w = Shown {
            title: "Look up".into(),
            when: "a fact".into(),
            inputs: vec![("thing".into(), "what it is about".into())],
            asks: vec![ask("city", "Secretville"), ask("town", "")],
            steps: vec![Step { action: "web.find".into(), args: vec![("query".into(), "<thing>".into())], note: "take the first".into() }],
            own: vec!["Be short".into()],
            pages: vec![ShownPage { heading: "Address".into(), text: "Leave it".into(), ..ShownPage::default() }],
            check: "it has a source".into(),
            problems: vec!["no result".into()],
            yours: vec!["when".into(), "asks".into()],
            ..Shown::default()
        };
        let l = goes(&w);
        assert_eq!(l.iter().map(|g| g.name).collect::<Vec<_>>(), ["Title", "When to use it", "What a request must say", "Questions before the start", "Steps", "Pages of the form", "Check of the answer", "What can go wrong", "Your rules"], "no examples, so no such part");
        assert_eq!(l.iter().filter(|g| g.yours).map(|g| g.name).collect::<Vec<_>>(), ["When to use it", "Questions before the start", "Your rules"]);
        let all = format!("{l:?}");
        assert!(!all.contains("Secretville") && all.contains("has a saved answer"));
        assert_eq!(l[3].lines[1], "<town>: Which city? (A | B)");
        assert_eq!(l[4].lines, ["1. web.find query=\"<thing>\" - take the first"]);
    }

    #[test]
    fn the_request_is_no_change_of_the_workflow() {
        let mut e = Edit::new(Shown { title: "Apply".into(), ..Shown::default() });
        e.on(Say::Wish(true));
        e.on(Say::Put(0, "x".into()));
        e.wish.text = Text::with_text("Add a question");
        assert!(e.wish.open && e.changed().is_empty());
        e.on(Say::Reset);
        assert_eq!((e.wish.open, plain(&e.wish.text).as_str()), (true, "Add a question"), "it stays when the changes are discarded");
        e.wish.reply = Some(Reply { proposal: 2, ..Reply::default() });
        e.on(Say::Reject);
        assert!(e.wish.proposal().is_none() && !e.wish.is_empty(), "the request can be changed and sent again");
        e.on(Say::Wish(false));
        assert!(!e.wish.open && !e.wish.is_empty());
    }

    #[test]
    fn an_answer_goes_with_the_request_and_is_not_lost() {
        let ask = |q: &str| Ok(format!("{{\"question\":\"{q}\"}}"));
        let mut e = Edit::new(Shown::default());
        e.wish.text = Text::with_text("Make it better");
        assert_eq!(e.wish.send(), ("Make it better".into(), vec![]));
        e.wish.answered(ask("For whom?"));
        assert!(e.wish.fixed() && !e.wish.ready(), "there is no answer yet");
        e.wish.answer = Text::with_text("For\nme");
        let first = ("For whom?".to_string(), "For me".to_string());
        assert_eq!(e.wish.send(), ("Make it better".into(), vec![first.clone()]));
        assert!(plain(&e.wish.answer).is_empty());
        e.wish.answered(Err("Stopped.".into()));
        assert!(e.wish.fixed() && e.wish.ready());
        assert_eq!(e.wish.send().1, [first.clone()], "the same goes there again");
        e.wish.answered(ask("How?"));
        e.wish.answer = Text::with_text("Shorter");
        assert_eq!(e.wish.send().1, [first, ("How?".into(), "Shorter".into())]);
        e.wish.answered(Ok("{\"proposal\":1}".into()));
        assert!(e.wish.said.len() == 2, "they are shown beside the proposal");
        e.on(Say::Reject);
        assert!(!e.wish.fixed() && e.wish.reply.is_none() && plain(&e.wish.text) == "Make it better");
        e.wish.said = vec![("Q".into(), "A".into())];
        e.wish.waits = true;
        e.wish.answered(Ok("{\"why\":\"I cannot do that.\"}".into()));
        assert!(!e.wish.fixed() && e.wish.reply.is_some(), "it gave up, so the request can be changed");
    }

    #[test]
    fn an_answer_counts_only_while_it_is_waited_for() {
        let mut w = Wish { text: Text::with_text("x"), ..Wish::default() };
        assert!(w.ready() && !Wish::default().ready() && !Wish { text: Text::with_text(&"x".repeat(MAX_REQUEST + 1)), ..Wish::default() }.ready());
        w.answered(Ok("{}".into()));
        assert_eq!(w.reply, None);
        w.waits = true;
        assert!(!w.ready());
        w.answered(Err("Stopped.".into()));
        assert!(w.ready() && w.problem == "There is no answer: Stopped." && w.proposal().is_none());
        w.waits = true;
        w.answered(Ok("{\"why\":\"Shorter\",\"changes\":[[\"Title\",\"a\",\"b\"]],\"kept\":[\"own\"],\"proposal\":4}".into()));
        assert_eq!(w.proposal(), Some(4));
        let (title, l) = w.reply.unwrap().says();
        assert!(title == "Claude has a proposal" && l[0] == "Shorter" && l[1].contains("your rules"));
        assert_eq!(Reply { question: "Which?".into(), ..Reply::default() }.says(), ("Claude asks you", vec!["Which?".to_string()]));
        assert_eq!(Reply { why: "It does that.".into(), ..Reply::default() }.says().0, "Claude changed nothing");
    }
}
