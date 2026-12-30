//! The editor of a workflow (part 3 of docs/ui-plan.md). What is typed here stays here until it is saved:
//! nothing that the service sends changes it. The steps are drawn as a way with stops (D111, `flow.rs`).

use std::collections::HashSet;

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, container, icon, text, text_editor, text_input};
use serde::{Deserialize, Serialize};

use crate::flow::{self, between, stop};
use crate::process::{State, badge, card, chip, faint, word};
use crate::wish::Wish;
use crate::{App, Message, Page, Task, art, short};

/// As the service has them (`workflows::MAX_OWN`, `MAX_TEXT`, `MAX_REQUEST`, `MAX_OPTIONS`).
pub const MAX_OWN: usize = 5;
pub const MAX_TEXT: usize = 400;
pub const MAX_REQUEST: usize = 27_000;
const MAX_OPTIONS: usize = 4;
const MAX_EXAMPLES: usize = 8;
const MAX_STEPS: usize = 8;
/// So many are shown before "Show all".
const FEW_VERSIONS: usize = 4;

/// A workflow as the service gives it (`editor::Shown`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub name: String,
    pub title: String,
    pub when: String,
    pub examples: Vec<String>,
    pub inputs: Vec<(String, String)>,
    pub asks: Vec<ShownAsk>,
    pub steps: Vec<Step>,
    pub own: Vec<String>,
    /// How to see that the answer is right, and what can go wrong. Only shown.
    pub check: String,
    pub problems: Vec<String>,
    /// The parts that the owner wrote: `title`, `when`, `examples`, `asks`.
    pub yours: Vec<String>,
    pub state: String,
    pub area: String,
    pub site: String,
    pub finished: bool,
    pub pages: Vec<ShownPage>,
    pub version: i64,
    /// What a step can do, with the names of its arguments. Empty for a form.
    pub actions: Vec<(String, Vec<String>)>,
    /// What is wrong with the file, each with its place.
    pub faults: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Step {
    pub action: String,
    pub args: Vec<(String, String)>,
    pub note: String,
}

/// A version as the service gives it (`editor::Version`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Version {
    n: i64,
    t: i64,
    by: String,
    what: String,
    first: bool,
    /// What it is, how it was, how it is now.
    changes: Vec<(String, String, String)>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ShownAsk {
    pub name: String,
    pub question: String,
    pub options: Vec<String>,
    pub answer: String,
    pub key: String,
    pub each: bool,
    pub secret: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ShownPage {
    pub mark: String,
    pub heading: String,
    pub text: String,
    pub sends: bool,
}

pub type Text = text_editor::Content<cosmic::Renderer>;

pub struct Ask {
    from: ShownAsk,
    question: String,
    options: Vec<String>,
    /// A choice that is typed and not added yet.
    option: String,
    always: bool,
    answer: String,
}

/// A step while it is edited.
pub struct Draft {
    action: String,
    args: Vec<(String, Text)>,
    note: Text,
    /// Its fields are shown.
    open: bool,
}

impl Draft {
    fn new(s: &Step) -> Draft {
        Draft { action: s.action.clone(), args: s.args.iter().map(|(k, v)| (k.clone(), Text::with_text(v))).collect(), note: Text::with_text(&s.note), open: false }
    }

    /// As it is saved: without the arguments that are left empty.
    fn step(&self) -> Step {
        let args = self.args.iter().map(|(k, v)| (k.clone(), v.text().trim().to_string())).filter(|a| !a.1.is_empty()).collect();
        Step { action: self.action.clone(), args, note: plain(&self.note) }
    }
}

/// The parts of the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Steps,
    When,
    Rules,
    Versions,
}

pub struct PagePart {
    from: ShownPage,
    text: Option<Text>,
}

pub struct Edit {
    pub from: Shown,
    title: String,
    when: Text,
    examples: Vec<String>,
    example: String,
    own: Vec<Text>,
    asks: Vec<Ask>,
    pages: Vec<PagePart>,
    steps: Vec<Draft>,
    tab: Tab,
    /// The questions show their fields.
    asks_open: bool,
    /// The field of a step where the cursor was last.
    last: Option<Field>,
    /// The words for `from.actions`.
    actions: Vec<String>,
    /// Newest first; nothing until they are read. Then those that show their difference, and whether all are shown.
    versions: Vec<Version>,
    versions_problem: String,
    open: HashSet<i64>,
    all: bool,
    /// What is wrong, by its place, as in `asks.0.question`.
    faults: Vec<(String, String)>,
    /// It is on its way to the service: nothing may be typed now.
    pub saving: bool,
    /// What became of the last save.
    note: String,
    /// "Let Claude edit this". It is no change of the workflow.
    pub wish: Wish,
}

/// Which text of several lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    When,
    Own(usize),
    Page(usize),
    /// Of a step: its argument, and its note.
    Arg(usize, usize),
    Note(usize),
    /// What Claude should change, and the answer to its question.
    Wish,
    WishAnswer,
}

#[derive(Clone, Debug)]
pub enum Say {
    Open(String),
    Read(Result<String, String>),
    Title(String),
    Text(Field, text_editor::Action),
    /// Tab leaves a text of several lines.
    Next,
    Example(String),
    AddExample,
    DropExample(usize),
    AddOwn,
    DropOwn(usize),
    AddPage(usize),
    DropPage(usize),
    Question(usize, String),
    Option(usize, String),
    AddOption(usize),
    DropOption(usize, usize),
    Always(usize, bool),
    Answer(usize, String),
    AddAsk,
    DropAsk(usize),
    /// A step of another workflow than a form.
    Action(usize, usize),
    AddArg(usize, String),
    /// At this place.
    AddStep(usize),
    /// Shows or hides the fields of a step; nothing = of the questions.
    Fields(Option<usize>),
    /// Puts a text where the cursor is in this step.
    Put(usize, String),
    Show(Tab),
    /// Opens or closes "Let Claude edit this".
    Wish(bool),
    AskClaude,
    /// The answer of Claude about the workflow with this name.
    Answered(String, Result<String, String>),
    StopClaude,
    /// The proposal of Claude is saved, or dropped.
    Accept,
    Accepted(Result<i64, String>),
    /// Also the questions and answers go; the request stays.
    Reject,
    DropStep(usize),
    /// Up is true.
    MoveStep(usize, bool),
    /// All as it was read.
    Reset,
    Save,
    Saved(Result<(i64, Vec<(String, String)>), String>),
    Versions(Result<String, String>),
    /// Shows the difference of a version.
    Differs(i64),
    AllVersions,
    Back(i64),
}

pub fn say(s: Say) -> Message {
    Message::Edit(s)
}

pub fn plain(t: &Text) -> String {
    t.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Edit {
    pub fn new(from: Shown) -> Edit {
        let ask = |a: &ShownAsk| Ask { from: a.clone(), question: a.question.clone(), options: a.options.clone(), option: String::new(), always: !a.answer.is_empty(), answer: a.answer.clone() };
        let page = |p: &ShownPage| PagePart { from: p.clone(), text: (!p.text.is_empty()).then(|| Text::with_text(&p.text)) };
        let actions = from.actions.iter().map(|(a, _)| flow::says(a, &[]).0).collect();
        Edit { steps: from.steps.iter().map(Draft::new).collect(), tab: Tab::Steps, asks_open: false, last: None, actions, versions: vec![], versions_problem: String::new(), open: HashSet::new(), all: false, faults: from.faults.clone(), saving: false, note: String::new(), wish: Wish::default(), title: from.title.clone(), when: Text::with_text(&from.when), examples: from.examples.clone(), example: String::new(), own: from.own.iter().map(|t| Text::with_text(t)).collect(), asks: from.asks.iter().map(ask).collect(), pages: from.pages.iter().map(page).collect(), from }
    }

    fn text(&mut self, f: Field) -> Option<&mut Text> {
        match f {
            Field::When => Some(&mut self.when),
            Field::Own(i) => self.own.get_mut(i),
            Field::Page(i) => self.pages.get_mut(i)?.text.as_mut(),
            Field::Arg(i, k) => self.steps.get_mut(i)?.args.get_mut(k).map(|a| &mut a.1),
            Field::Note(i) => self.steps.get_mut(i).map(|s| &mut s.note),
            Field::Wish => Some(&mut self.wish.text).filter(|_| !self.wish.waits),
            Field::WishAnswer => Some(&mut self.wish.answer).filter(|_| !self.wish.waits),
        }
    }

    /// The parts that are not as they were read, in words.
    pub fn changed(&self) -> Vec<&'static str> {
        let own: Vec<String> = self.own.iter().map(plain).filter(|t| !t.is_empty()).collect();
        let asks = self.asks.len() != self.from.asks.len() || self.asks.iter().any(|a| a.question != a.from.question || a.options != a.from.options || a.kept() != a.from.answer);
        let pages = self.pages.iter().any(|p| p.text.as_ref().map(plain).unwrap_or_default() != p.from.text);
        let l = [(self.title.trim() != self.from.title, "title"), (plain(&self.when) != self.from.when, "when to use it"), (self.examples != self.from.examples, "examples"), (own != self.from.own, "instructions"), (pages, "pages"), (asks, "questions"), (self.steps() != self.from.steps.iter().map(|s| Draft::new(s).step()).collect::<Vec<_>>(), "steps")];
        l.into_iter().filter(|x| x.0).map(|x| x.1).collect()
    }
}

impl Edit {
    /// Empty lines go, so that the places of what is wrong are those on the page.
    fn tidy(&mut self) {
        self.own.retain(|t| !plain(t).is_empty());
        for p in &mut self.pages {
            p.text = p.text.take().filter(|t| !plain(t).is_empty());
        }
        // What stands in the field for one more counts too.
        self.on(Say::AddExample);
        for i in 0..self.asks.len() {
            self.on(Say::AddOption(i));
        }
    }

    fn steps(&self) -> Vec<Step> {
        self.steps.iter().map(Draft::step).collect()
    }

    /// A step that points to one that is gone cannot be done.
    fn check(&mut self) -> bool {
        self.faults = self.steps().iter().enumerate().filter(|(_, s)| s.args.iter().map(|a| a.1.as_str()).chain([s.note.as_str()]).any(flow::lost)).map(|(i, _)| (format!("steps.{i}"), "This points to a step that you removed. Write another number in place of the ?.".into())).collect();
        self.faults.is_empty()
    }

    /// For the service (`editor::Edited`).
    fn text_of(&self) -> String {
        let asks: Vec<_> = self.asks.iter().map(|a| serde_json::json!({"name": a.from.name, "question": a.question.trim(), "options": a.options, "answer": a.kept()})).collect();
        let pages: Vec<_> = self.pages.iter().filter_map(|p| Some((p.from.mark.clone(), plain(p.text.as_ref()?)))).collect();
        serde_json::json!({"title": self.title.trim(), "when": plain(&self.when), "examples": self.examples, "asks": asks, "steps": self.steps(), "own": self.own.iter().map(plain).collect::<Vec<_>>(), "pages": pages}).to_string()
    }

    /// The line below a field that says what is wrong with it.
    fn fault<'a>(&self, at: &str) -> Option<Element<'a, Message>> {
        let l: Vec<&str> = self.faults.iter().filter(|f| f.0 == at).map(|f| f.1.as_str()).collect();
        (!l.is_empty()).then(|| wrong(l.join(" ")))
    }

    /// What is wrong with no place on the page.
    fn elsewhere(&self) -> String {
        let here = |at: &str| ["title", "when", "own", "asks", "steps", "examples", "pages"].iter().any(|p| at == *p || at.strip_prefix(p).is_some_and(|r| r.starts_with('.')));
        self.faults.iter().filter(|f| !here(&f.0)).map(|f| f.1.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Something is wrong here: icon and words.
pub fn wrong<'a>(why: String) -> Element<'a, Message> {
    widget::row::with_capacity(2).spacing(theme::spacing().space_xxs).align_y(Alignment::Center).push(icon::from_name("dialog-warning-symbolic").size(14).icon()).push(text::caption(why)).into()
}

impl Ask {
    /// The answer that is always used; empty = ask each time.
    fn kept(&self) -> &str {
        if self.always { self.answer.trim() } else { "" }
    }
}

impl App {
    pub fn on_edit(&mut self, s: Say) -> Task<Message> {
        match s {
            Say::Open(name) => {
                // What was typed and not saved is still there.
                if self.edit.as_ref().is_some_and(|e| e.from.name == name && !e.changed().is_empty()) {
                    return self.go(Page::Edit);
                }
                self.edit_problem = String::new();
                // A request to Claude that is not sent yet stays too, but the workflow is read again.
                let old = self.edit.take();
                // Nobody would see the answer about another workflow.
                let stop = if old.as_ref().is_some_and(|e| e.wish.waits && e.from.name != name) { self.stop_claude() } else { Task::none() };
                self.edit = old.filter(|e| e.from.name == name && !e.wish.is_empty());
                return Task::batch([stop, self.go(Page::Edit), self.read_edit(name)]);
            }
            Say::Read(r) => match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                Ok(w) => {
                    let w: Shown = w;
                    let mut new = Edit::new(w);
                    // After a save the page stays as it was.
                    if let Some(old) = self.edit.take().filter(|e| e.from.name == new.from.name) {
                        (new.tab, new.asks_open) = (old.tab, old.asks_open);
                        (new.versions, new.note, new.open, new.all) = (old.versions, old.note, old.open, old.all);
                        new.wish = old.wish;
                        if old.from.version != new.from.version {
                            // It was an answer about the old text.
                            new.wish.reply = None;
                        }
                    }
                    let name = new.from.name.clone();
                    self.edit = Some(new);
                    return self.call(move |a| async move { a.versions(&name).await }, |r| say(Say::Versions(r)));
                }
                Err(why) => self.edit_problem = why,
            },
            Say::Save => {
                let Some(e) = self.edit.as_mut().filter(|e| !e.saving) else { return Task::none() };
                e.tidy();
                if !e.check() {
                    e.note = "Not saved. The marked steps are not right.".into();
                    return Task::none();
                }
                (e.saving, e.note) = (true, String::new());
                let (name, base, text) = (e.from.name.clone(), e.from.version, e.text_of());
                return self.call(move |a| async move { a.save_workflow(&name, base, &text).await }, |r| say(Say::Saved(r)));
            }
            Say::Back(n) => {
                let Some(e) = self.edit.as_mut().filter(|e| !e.saving) else { return Task::none() };
                (e.saving, e.note) = (true, String::new());
                let (name, base) = (e.from.name.clone(), e.from.version);
                return self.call(move |a| async move { a.go_back(&name, base, n).await }, |r| say(Say::Saved(r)));
            }
            Say::Saved(r) => {
                let Some(e) = self.edit.as_mut() else { return Task::none() };
                e.saving = false;
                match r {
                    Ok((n, faults)) if faults.is_empty() => {
                        e.note = format!("Saved as version {n}");
                        let name = e.from.name.clone();
                        return self.read_edit(name);
                    }
                    Ok((n, faults)) => {
                        // Saved once more, it goes over the version that came in between.
                        (e.from.version, e.faults) = (n, faults);
                        e.note = Some(e.elsewhere()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Not saved. The marked fields are not right.".into());
                    }
                    Err(why) => e.note = format!("Not saved: {why}"),
                }
            }
            Say::Versions(r) => {
                let Some(e) = self.edit.as_mut() else { return Task::none() };
                match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                    Ok(l) => (e.versions, e.versions_problem) = (l, String::new()),
                    Err(why) => e.versions_problem = why,
                }
            }
            Say::AskClaude => {
                let Some(e) = self.edit.as_mut().filter(|e| e.changed().is_empty() && e.wish.ready()) else { return Task::none() };
                let (text, said) = e.wish.send();
                let (name, base) = (e.from.name.clone(), e.from.version);
                let of = name.clone();
                return self.call(move |a| async move { a.edit_with_claude(&name, base, &text, said).await }, |r| say(Say::Answered(of, r)));
            }
            Say::Answered(name, r) => {
                if let Some(e) = self.edit.as_mut().filter(|e| e.from.name == name) {
                    e.wish.answered(r);
                }
            }
            Say::StopClaude => return self.stop_claude(),
            Say::Accept => {
                let Some(e) = self.edit.as_mut().filter(|e| !e.saving) else { return Task::none() };
                let Some(n) = e.wish.proposal() else { return Task::none() };
                (e.saving, e.wish.problem) = (true, String::new());
                let name = e.from.name.clone();
                return self.call(move |a| async move { a.accept_edit(&name, n).await }, |r| say(Say::Accepted(r)));
            }
            Say::Accepted(r) => {
                let Some(e) = self.edit.as_mut() else { return Task::none() };
                e.saving = false;
                match r {
                    // The page shows the new steps, and says that they are saved.
                    Ok(n) => (e.wish, e.note, e.tab) = (Wish::default(), format!("Saved as version {n}"), Tab::Steps),
                    Err(why) => (e.wish.reply, e.wish.problem) = (None, format!("Not saved: {why}")),
                }
                let name = e.from.name.clone();
                return self.read_edit(name);
            }
            Say::Next => return cosmic::iced::widget::operation::focus_next(),
            Say::Show(tab) => {
                self.edit.iter_mut().for_each(|e| e.tab = tab);
                return cosmic::iced::widget::operation::snap_to(self.list_id.clone(), cosmic::iced::widget::scrollable::RelativeOffset::START);
            }
            s => {
                if let Some(e) = &mut self.edit {
                    e.on(s);
                }
            }
        }
        Task::none()
    }
}

impl App {
    fn stop_claude(&self) -> Task<Message> {
        // What becomes of it comes as the answer.
        self.call(|a| async move { a.stop_edit().await }, |_| say(Say::Next)).discard()
    }

    fn read_edit(&self, name: String) -> Task<Message> {
        self.call(move |a| async move { a.workflow(&name).await }, |r| say(Say::Read(r)))
    }
}

impl Edit {
    /// What the message is about is there.
    fn has(&self, s: &Say) -> bool {
        match s {
            Say::DropExample(i) => *i < self.examples.len(),
            Say::DropOwn(i) => *i < self.own.len(),
            Say::AddPage(i) | Say::DropPage(i) => *i < self.pages.len(),
            Say::Question(i, _) | Say::Option(i, _) | Say::AddOption(i) | Say::Always(i, _) | Say::Answer(i, _) | Say::DropAsk(i) => *i < self.asks.len(),
            Say::DropOption(i, k) => self.asks.get(*i).is_some_and(|a| *k < a.options.len()),
            Say::Action(i, _) | Say::AddArg(i, _) | Say::Fields(Some(i)) | Say::Put(i, _) | Say::DropStep(i) => *i < self.steps.len(),
            Say::AddStep(i) => *i <= self.steps.len() && self.steps.len() < MAX_STEPS,
            Say::MoveStep(i, up) => *i < self.steps.len() && if *up { *i > 0 } else { i + 1 < self.steps.len() },
            _ => true,
        }
    }

    pub fn on(&mut self, s: Say) {
        // The places of what is wrong would no longer be right.
        if matches!(s, Say::DropExample(_) | Say::DropOwn(_) | Say::DropAsk(_) | Say::DropStep(_) | Say::AddStep(_) | Say::MoveStep(..) | Say::DropPage(_)) {
            self.faults.clear();
            self.last = None;
        }
        match s {
            // What is typed now would be lost when the saved text comes back.
            Say::Differs(_) | Say::AllVersions => {}
            Say::Fields(_) if self.has(&s) => {}
            _ if self.saving => return,
            // A click that came from the page before it was read again: its place may be gone.
            _ if !self.has(&s) => return,
            _ => {}
        }
        match s {
            Say::Title(t) => self.title = t,
            Say::Text(f, a) => {
                self.last = Some(f);
                if let Some(t) = self.text(f) {
                    t.perform(a);
                }
            }
            Say::Example(t) => self.example = t,
            Say::AddExample => {
                let t = std::mem::take(&mut self.example).trim().to_string();
                self.examples.extend((!t.is_empty()).then_some(t));
            }
            Say::DropExample(i) => drop(self.examples.remove(i)),
            Say::AddOwn => self.own.push(Text::new()),
            Say::DropOwn(i) => drop(self.own.remove(i)),
            Say::AddPage(i) => self.pages[i].text = Some(Text::new()),
            Say::DropPage(i) => self.pages[i].text = None,
            Say::Question(i, t) => self.asks[i].question = t,
            Say::Option(i, t) => self.asks[i].option = t,
            Say::AddOption(i) => {
                let a = &mut self.asks[i];
                let t = std::mem::take(&mut a.option).trim().to_string();
                a.options.extend((!t.is_empty()).then_some(t));
            }
            Say::DropOption(i, k) => drop(self.asks[i].options.remove(k)),
            Say::Always(i, on) => self.asks[i].always = on,
            Say::Answer(i, t) => self.asks[i].answer = t,
            Say::AddAsk => self.asks.push(Ask { from: ShownAsk::default(), question: String::new(), options: vec![], option: String::new(), always: false, answer: String::new() }),
            Say::DropAsk(i) => drop(self.asks.remove(i)),
            Say::Action(i, k) => {
                if let Some((a, args)) = self.from.actions.get(k) {
                    let s = &mut self.steps[i];
                    s.action.clone_from(a);
                    s.args.retain(|x| args.contains(&x.0));
                    self.last = None;
                }
            }
            Say::AddArg(i, name) => self.steps[i].args.push((name, Text::new())),
            Say::Put(i, t) => {
                let here = self.last.filter(|f| matches!(f, Field::Arg(k, _) | Field::Note(k) if *k == i));
                let f = here.unwrap_or(if self.steps[i].args.is_empty() { Field::Note(i) } else { Field::Arg(i, 0) });
                if let Some(x) = self.text(f) {
                    x.perform(text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(t))));
                }
            }
            Say::Fields(None) => self.asks_open = !self.asks_open,
            Say::Fields(Some(i)) => self.steps[i].open = !self.steps[i].open,
            Say::AddStep(at) => {
                let action = self.from.actions.iter().map(|a| a.0.as_str()).find(|a| !["ask", "reply"].contains(a)).unwrap_or("reply");
                let new = Draft { open: true, ..Draft::new(&Step { action: action.into(), ..Step::default() }) };
                self.renumber(|n| Some(if n > at { n + 1 } else { n }));
                self.steps.insert(at, new);
            }
            Say::DropStep(i) => {
                self.steps.remove(i);
                self.renumber(|n| match n.cmp(&(i + 1)) {
                    std::cmp::Ordering::Less => Some(n),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(n - 1),
                });
                self.check();
            }
            Say::MoveStep(i, up) => {
                let k = if up { i - 1 } else { i + 1 };
                self.steps.swap(i, k);
                self.renumber(|n| Some(if n == i + 1 { k + 1 } else if n == k + 1 { i + 1 } else { n }));
            }
            Say::Reset => {
                let new = Edit::new(self.from.clone());
                let old = std::mem::replace(self, new);
                (self.tab, self.versions, self.open, self.all) = (old.tab, old.versions, old.open, old.all);
                self.wish = old.wish;
            }
            Say::Differs(n) => {
                if !self.open.remove(&n) {
                    self.open.insert(n);
                }
            }
            Say::AllVersions => self.all = true,
            Say::Wish(on) => self.wish.open = on,
            Say::Reject => self.wish.restart(),
            Say::Open(_) | Say::Read(_) | Say::Next | Say::Show(_) | Say::Save | Say::Saved(_) | Say::Versions(_) | Say::Back(_) | Say::AskClaude | Say::Answered(..) | Say::StopClaude | Say::Accept | Say::Accepted(_) => {}
        }
    }
}

impl Edit {
    /// What points to a step gets its new number.
    fn renumber(&mut self, to: impl Fn(usize) -> Option<usize>) {
        for s in &mut self.steps {
            for x in s.args.iter_mut().map(|a| &mut a.1).chain([&mut s.note]) {
                let (old, new) = (x.text(), flow::moved(&x.text(), &to));
                if old != new {
                    *x = Text::with_text(&new);
                }
            }
        }
    }
}

/// A small round button with only an icon; `name` is for the screen reader and the tooltip.
fn small<'a>(sign: &'static str, name: String, to: Option<Say>) -> Element<'a, Message> {
    let b = button::icon(icon::from_name(sign).size(16)).name(name.clone()).padding(6).on_press_maybe(to.map(say));
    widget::tooltip(b, text::caption(name), widget::tooltip::Position::Top).into()
}

/// A short text with a cross that takes it away.
fn token<'a>(t: &'a str, name: String, drop: Say) -> Element<'a, Message> {
    let s = theme::spacing();
    let style = Container::custom(|t| {
        let on = Color::from(t.cosmic().on_bg_color());
        container::Style { text_color: Some(on), icon_color: Some(on), background: Some(Background::Color(Color { a: 0.08, ..on })), border: Border { radius: 14.0.into(), ..Default::default() }, ..Default::default() }
    });
    let x = button::icon(icon::from_name("window-close-symbolic").size(12)).name(name).padding(4).on_press(say(drop));
    container(widget::row::with_capacity(2).spacing(s.space_xxxs).align_y(Alignment::Center).push(text::body(t)).push(x)).padding([1, s.space_xxxs, 1, s.space_xs]).class(style).into()
}

/// Choices: beside each other when they are short, else one below the other.
fn tokens<'a>(l: Vec<(&'a str, String, Say)>, narrow: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    if l.iter().any(|x| x.0.chars().count() > if narrow { 26 } else { 60 }) {
        return widget::column::with_children(l.into_iter().map(|(t, name, drop)| sentence(t, name, drop)).collect::<Vec<_>>()).spacing(s.space_xxs).into();
    }
    widget::flex_row(l.into_iter().map(|(t, name, drop)| token(t, name, drop)).collect()).row_spacing(s.space_xxs).column_spacing(s.space_xxs).into()
}

/// A whole sentence takes a line of its own, so that it can wrap.
fn sentence<'a>(t: &'a str, name: String, drop: Say) -> Element<'a, Message> {
    let s = theme::spacing();
    let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(text::body(t).width(Length::Fill)).push(small("window-close-symbolic", name, Some(drop)));
    container(row).padding([2, s.space_xxs, 2, s.space_xs]).width(Length::Fill).class(flow::ground()).into()
}

/// A text of several lines, and how much of it is used.
pub fn area<'a>(f: Field, t: &'a Text, hint: &'static str) -> Element<'a, Message> {
    let max = if matches!(f, Field::Wish) { MAX_REQUEST } else { MAX_TEXT };
    lines(t, hint, max, move |a| say(Say::Text(f, a)), say(Say::Next))
}

/// The same for any page. `next`: the Tab key goes to the next field.
pub fn lines<'a>(t: &'a Text, hint: &'static str, max: usize, act: impl Fn(text_editor::Action) -> Message + 'a, next: Message) -> Element<'a, Message> {
    let s = theme::spacing();
    let n = plain(t).chars().count();
    let keys = move |k: text_editor::KeyPress| {
        use cosmic::iced::keyboard::{Key, key::Named};
        if k.key == Key::Named(Named::Tab) { Some(text_editor::Binding::Custom(next.clone())) } else { text_editor::Binding::from_key_press(k) }
    };
    let field = text_editor::text_editor(t).placeholder(hint).on_action(act).key_binding(keys).padding([s.space_xxs, s.space_xxs]).size(14.0).height(Length::Shrink).min_height(20.0).style(paper);
    let used = (n > max * 3 / 4).then(|| word(if n > max { format!("{n} of {max} characters: too long") } else { format!("{n} of {max} characters") }));
    widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(field).push_maybe(used).into()
}

/// A text of several lines looks like a text field of one line.
fn paper(t: &cosmic::Theme, status: text_editor::Status) -> text_editor::Style {
    let c = t.cosmic();
    let focus = matches!(status, text_editor::Status::Focused { .. });
    let color = if focus { c.accent_color().into() } else { faint(c, 0.25) };
    text_editor::Style { background: Background::Color(faint(c, 0.03)), border: Border { radius: c.radius_s().into(), width: if focus { 2.0 } else { 1.0 }, color }, placeholder: faint(c, 0.7), value: faint(c, 1.0), selection: Color { a: 0.35, ..Color::from(c.accent_color()) } }
}

pub fn labelled<'a>(name: impl Into<std::borrow::Cow<'a, str>> + 'a, c: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    widget::column::with_capacity(2).spacing(theme::spacing().space_xxs).push(text::caption_heading(name)).push(c).into()
}

/// A field, and below it what is wrong with it.
fn under<'a>(field: impl Into<Element<'a, Message>>, why: Option<Element<'a, Message>>) -> Element<'a, Message> {
    widget::column::with_capacity(2).spacing(theme::spacing().space_xxxs).width(Length::Fill).push(field).push_maybe(why).into()
}

/// One of a few that exclude each other. It looks like a radio button, which the Tab key would not reach.
pub fn choice<'a>(name: impl Into<std::borrow::Cow<'a, str>>, on: bool, pick: Message) -> Element<'a, Message> {
    let (s, name) = (theme::spacing(), name.into());
    let said = format!("{name}{}", if on { ", chosen" } else { "" });
    let mark = icon::from_name(if on { "radio-checked-symbolic" } else { "radio-symbolic" }).size(16);
    let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(mark).push(text::body(name));
    button::custom(row).padding([s.space_xxxs, s.space_xxs]).class(theme::Button::Icon).name(said).on_press(pick).into()
}

/// A part of the editor: what it is, a line about it, and its fields.
pub fn part<'a>(title: &'a str, about: &'a str, end: Option<Element<'a, Message>>, c: Element<'a, Message>) -> Element<'a, Message> {
    let s = theme::spacing();
    let head = widget::row::with_capacity(2).align_y(Alignment::Center).push(text::heading(title).width(Length::Fill)).push_maybe(end);
    let head = widget::column::with_capacity(2).spacing(s.space_xxxs).push(head).push_maybe((!about.is_empty()).then(|| word(about)));
    card(container(widget::column::with_capacity(2).spacing(s.space_s).push(head).push(c)).padding(s.space_s), None)
}

fn add<'a>(label: &'static str, to: Option<Say>) -> Element<'a, Message> {
    button::text(label).leading_icon(icon::from_name("list-add-symbolic").size(16)).on_press_maybe(to.map(say)).into()
}

/// The state of a workflow: icon and word.
pub fn state_of(state: &str, finished: bool) -> (State, &'static str) {
    match state {
        "paused" => (State::Waits, "Paused"),
        _ if !finished => (State::NotYet, "Not finished"),
        "checked" => (State::Done, "Checked"),
        _ => (State::Running, "New"),
    }
}

impl App {
    pub fn view_edit(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let narrow = self.core.is_condensed();
        let back = button::text("Workflows").leading_icon(icon::from_name("go-previous-symbolic").size(16)).on_press(Message::Go(Page::Workflows));
        let c = widget::column::with_capacity(8).spacing(s.space_s).push(back);
        let Some(e) = &self.edit else {
            return c.push(text::body(if self.edit_problem.is_empty() { "Reading the workflow".into() } else { format!("The workflow cannot be read: {}", self.edit_problem) })).into();
        };
        let f = &e.from;
        let (state, name) = state_of(&f.state, f.finished);
        let about = format!("{}  ·  Version {}", if f.site.is_empty() { crate::flows::area(&f.area) } else { &f.site }, f.version);
        // The run takes the saved text.
        let why_not = if !f.faults.is_empty() { "Something in this workflow is not right yet" } else if !e.changed().is_empty() { "Save or discard your changes first" } else { "" };
        let run = button::standard("Run").leading_icon(icon::from_name("media-playback-start-symbolic").size(16)).on_press_maybe(why_not.is_empty().then(|| Message::Start(crate::start::Say::Open(f.name.clone()))));
        let run: Element<'_, Message> = if why_not.is_empty() { run.into() } else { widget::tooltip(run, text::caption(why_not), widget::tooltip::Position::Bottom).into() };
        let runs = button::standard("Runs").on_press(Message::Runs(f.name.clone(), f.title.clone()));
        let share = self.workflows.iter().find(|w| w.name == f.name).and_then(|w| w.share(44.0));
        let sign = art::tile(if f.site.is_empty() { &f.area } else { "web" }, 48.0);
        // Claude gets the saved text too. The click only opens the view, so nothing is sent by it.
        let claude = self.claude.then(|| {
            let clean = e.changed().is_empty();
            let b = button::standard("Let Claude edit this").on_press_maybe((clean && !e.saving && !e.wish.open).then(|| say(Say::Wish(true))));
            if clean { Element::from(b) } else { widget::tooltip(b, text::caption("Save or discard your changes first"), widget::tooltip::Position::Bottom).into() }
        });
        // With one more button there is no room for them beside the title.
        let below = narrow || claude.is_some();
        let buttons: Vec<Element<'_, Message>> = [Some(badge(state, name)), share, Some(runs.into()), Some(run), claude].into_iter().flatten().collect();
        let head: Element<'_, Message> = if below {
            let buttons = widget::flex_row(buttons).align_items(Alignment::Center).row_spacing(s.space_xs).column_spacing(s.space_s);
            widget::column::with_capacity(2).spacing(s.space_xs).push(flow::top(sign, &f.title, about, None)).push(buttons).into()
        } else {
            flow::top(sign, &f.title, about, Some(widget::row::with_children(buttons).spacing(s.space_s).align_y(Alignment::Center).into()))
        };
        if e.wish.open {
            return c.push(head).push(e.view_wish()).into();
        }
        c.push(head).push(e.view_tabs()).push(match e.tab {
            Tab::Steps => e.view_way(narrow),
            Tab::When => e.view_what(),
            Tab::Rules => e.view_own(),
            Tab::Versions => e.view_versions(),
        }).into()
    }

    /// Below the editor: what is not saved yet.
    pub fn view_edit_box(&self) -> Option<Element<'_, Message>> {
        let s = theme::spacing();
        let e = self.edit.as_ref()?;
        if e.wish.open {
            return Some(e.view_wish_box());
        }
        let l = e.changed();
        let bad = !e.faults.is_empty() || e.note.starts_with("Not saved");
        let words = match () {
            _ if e.saving => "Saving".into(),
            _ if bad && !e.note.is_empty() => e.note.clone(),
            _ if bad => Some(e.elsewhere()).filter(|t| !t.is_empty()).unwrap_or_else(|| "The marked fields are not right, so I do not use this workflow.".into()),
            _ if !l.is_empty() => format!("Not saved yet: {}", l.join(", ")),
            _ if !e.note.is_empty() => e.note.clone(),
            _ => "Nothing changed".into(),
        };
        let mark = if bad { Some("dialog-warning-symbolic") } else if l.is_empty() && !e.note.is_empty() { Some("object-select-symbolic") } else { None };
        let save = button::suggested("Save as a new version").on_press_maybe((!l.is_empty() && !e.saving).then(|| say(Say::Save)));
        let row = widget::row::with_capacity(4).spacing(s.space_xs).align_y(Alignment::Center).push_maybe(mark.map(|m| icon::from_name(m).size(16).icon())).push(text::body(words).width(Length::Fill));
        let row = row.push_maybe((!l.is_empty() && !e.saving).then(|| button::text("Discard").on_press(say(Say::Reset)))).push(save);
        Some(container(row).width(Length::Fill).max_width(crate::WIDTH).into())
    }
}

impl Edit {
    /// The tab where a part stands, by its place or by its word in `changed`.
    fn tab_of(at: &str) -> Tab {
        match at.split('.').next().unwrap_or_default() {
            "title" | "when" | "examples" | "when to use it" => Tab::When,
            "own" | "instructions" => Tab::Rules,
            _ => Tab::Steps,
        }
    }

    /// The parts. A mark says where something is wrong, or changed and not saved.
    fn view_tabs(&self) -> Element<'_, Message> {
        let changed = self.changed();
        let one = |(name, tab): (&'static str, Tab)| {
            let mark = if self.faults.iter().any(|f| Edit::tab_of(&f.0) == tab) {
                Some(("dialog-warning-symbolic", "something is not right"))
            } else if changed.iter().any(|c| Edit::tab_of(c) == tab) {
                Some(("document-edit-symbolic", "changed"))
            } else {
                None
            };
            flow::tab(name, mark, self.tab == tab, say(Say::Show(tab)))
        };
        let l = [("Steps", Tab::Steps), ("When to use it", Tab::When), ("Your rules", Tab::Rules), ("Versions", Tab::Versions)].map(one);
        widget::column::with_capacity(2).push(widget::flex_row(l.into()).column_spacing(theme::spacing().space_xxs)).push(widget::divider::horizontal::default()).into()
    }

    fn view_what(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let title = text_input("A few words", &self.title).on_input(|t| say(Say::Title(t))).width(Length::Fill);
        // Whole sentences, each on a line of its own.
        let l = self.examples.iter().enumerate().map(|(i, t)| sentence(t, format!("Remove the example {t}"), Say::DropExample(i)));
        let more = (self.examples.len() < MAX_EXAMPLES).then(|| text_input("Another request of this kind, then Enter", &self.example).on_input(|t| say(Say::Example(t))).on_submit(|_| say(Say::AddExample)).width(Length::Fill));
        let examples = widget::column::with_capacity(self.examples.len() + 3).spacing(s.space_xxs).extend(l).push_maybe(more).push_maybe(self.fault("examples")).extend((0..self.examples.len()).filter_map(|i| self.fault(&format!("examples.{i}"))));
        let c = widget::column::with_capacity(3).spacing(s.space_m).push(labelled("Title", under(title, self.fault("title")))).push(labelled("Use it for", under(area(Field::When, &self.when, "For which requests it is, and for which not"), self.fault("when")))).push(labelled("You could ask for it like this", examples));
        part("When to use it", "The model on this computer reads this to find the right workflow for a request.", None, c.into())
    }

    fn view_own(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.own.len() + 2).spacing(s.space_xs);
        for (i, t) in self.own.iter().enumerate() {
            let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center);
            c = c.push(row.push(under(area(Field::Own(i), t, "Such as: write all dates as day, month, year"), self.fault(&format!("own.{i}")))).push(small("user-trash-symbolic", format!("Remove rule {}", i + 1), Some(Say::DropOwn(i)))));
        }
        c = c.push(add("Add a rule", (self.own.len() < MAX_OWN).then_some(Say::AddOwn))).push_maybe(self.fault("own"));
        let end = word(format!("{} of {MAX_OWN}", self.own.len()));
        part("Your rules", "The model gets them in every run, in your words. They switch off no question: I still ask before I send, confirm or change something, and about visa, pay and health. In a run with Claude they go to Anthropic.", Some(end), c.into())
    }

    /// The whole way: when it starts, what I ask before, each step or page, and the answer.
    fn view_way(&self, narrow: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let form = !self.pages.is_empty() || self.from.actions.is_empty();
        let hint = if form { "This is what I do with the form, from top to bottom. An instruction for a page reaches the model only when that page is open." } else { "This is what I do, from top to bottom. The model can leave a step out when it is not needed. Press a step to change it, or + to put one in between." };
        let mut c = widget::column::with_capacity(self.steps.len() * 2 + 8).push(container(word(hint)).padding([0, 0, s.space_s, 0]));
        c = c.push(stop(art::tile("start", flow::SIGN), false, true, self.view_begin())).push(between(None));
        c = c.push(stop(art::tile("ask", flow::SIGN), true, true, self.view_before(narrow)));
        if form {
            for (i, p) in self.pages.iter().enumerate() {
                c = c.push(between(None)).push(stop(art::step(if p.from.sends { "page.send" } else { "page.fill" }, flow::SIGN), true, true, self.view_page(i, p)));
            }
            if !self.from.finished {
                let t = widget::column::with_capacity(2).spacing(2).push(text::heading("The pages after this")).push(word("I did not come further yet. I learn them in the next run."));
                c = c.push(between(None)).push(stop(art::tile("web", flow::SIGN), true, true, card(container(t).padding(s.space_s), None)));
            }
            let t = widget::column::with_capacity(2).spacing(2).push(text::heading("Give the answer")).push(word("What the last page says, and what is left for you to do."));
            c = c.push(between(None)).push(stop(art::tile("reply", flow::SIGN), true, false, card(container(t).padding(s.space_s), None)));
            return c.push_maybe(self.fault("pages")).into();
        }
        let more = self.steps.len() < MAX_STEPS;
        let plus = |at: usize| between(more.then(|| small("list-add-symbolic", if at == self.steps.len() { "Add a step at the end".into() } else { format!("Add a step before step {}", at + 1) }, Some(Say::AddStep(at)))));
        for (i, x) in self.steps.iter().enumerate() {
            c = c.push(plus(i)).push(stop(art::step(&x.action, flow::SIGN), true, i + 1 < self.steps.len() || x.action != "reply", self.view_step(i, x, narrow)));
        }
        if self.steps.last().is_none_or(|x| x.action != "reply") {
            c = c.push(plus(self.steps.len()));
        }
        let end = if more { format!("{} of at most {MAX_STEPS} steps", self.steps.len()) } else { format!("{MAX_STEPS} steps: that is the most a workflow can have") };
        c.push(container(widget::column::with_capacity(2).push(word(end)).push_maybe(self.fault("steps"))).padding([s.space_xs, 0, 0, s.space_xxl])).into()
    }

    /// The first stop: a request of this kind, and what it must say.
    fn view_begin(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let ask = self.examples.first().map(|t| text::body(format!("\u{201c}{}\u{201d}", short(t, 160))));
        let needs = self.from.inputs.iter().map(|(n, about)| (crate::start::words(n), about.clone())).collect::<Vec<_>>();
        let needs = needs.into_iter().map(|(n, about)| {
            let r = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(chip(n)).push(container(word(about)).width(Length::Fill));
            Element::from(r)
        });
        let c = widget::column::with_capacity(6).spacing(s.space_xs).push(text::heading("You ask for it")).push_maybe(ask).push_maybe((!self.from.inputs.is_empty()).then(|| word("Your request has to say:"))).extend(needs);
        card(container(c).padding(s.space_s), None)
    }

    /// The questions before the start: in short, or with their fields.
    fn view_before(&self, narrow: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let bad = self.faults.iter().any(|f| f.0.starts_with("asks"));
        let open = self.asks_open || bad;
        let title = match self.asks.len() {
            0 => "I ask you nothing before the start".to_string(),
            1 => "I ask you one question".into(),
            n => format!("I ask you {n} questions"),
        };
        let mut c = widget::column::with_capacity(self.asks.len() + 2).spacing(s.space_xs).push(head(title, None, open));
        if !open {
            for a in &self.asks {
                let how = if !a.from.key.is_empty() { format!("From My data: {}", a.from.key.replace('_', " ")) } else if a.kept().is_empty() { "I ask each time".into() } else { format!("Always: {}", short(a.kept(), 40)) };
                let t = text::body(if a.question.is_empty() { "A question without words" } else { &a.question });
                c = c.push(widget::column::with_capacity(2).spacing(s.space_xxxs).push(t).push(widget::row::with_capacity(1).push(chip(how))));
            }
        }
        let name = if open { "Hide the fields of the questions" } else { "Change the questions" };
        self.fold(c.into(), name.into(), Say::Fields(None), open.then(|| self.view_asks(narrow)), bad)
    }

    /// A card whose upper part opens and closes the fields below it.
    fn fold<'a>(&'a self, c: Element<'a, Message>, name: String, to: Say, fields: Option<Element<'a, Message>>, bad: bool) -> Element<'a, Message> {
        let s = theme::spacing();
        let open = fields.is_some();
        let r = theme::active().cosmic().corner_radii.radius_m;
        let shape = if open { [r[0], r[1], 0.0, 0.0] } else { r };
        let b = button::custom(c).name(name).class(theme::Button::ListItem(shape)).padding(s.space_s).width(Length::Fill).on_press(say(to));
        let mut l = widget::column::with_capacity(3).push(b);
        if let Some(f) = fields {
            l = l.push(widget::divider::horizontal::light()).push(container(f).padding(s.space_s));
        }
        card(l, if bad { Some(State::Failed) } else if open { Some(State::Running) } else { None })
    }

    fn view_page<'a>(&'a self, i: usize, p: &'a PagePart) -> Element<'a, Message> {
        let s = theme::spacing();
        let name = if p.from.heading.is_empty() { format!("Page {}", i + 1) } else { p.from.heading.clone() };
        let place = format!("pages.{}", p.from.mark);
        let words = widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::heading(format!("{}. {name}", i + 1))).push(word(if p.from.sends { "I fill in the page, and ask you before I send it" } else { "I fill in the page and go on" }));
        let row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(words).push_maybe(p.from.sends.then(|| badge(State::Waits, "Asks you")));
        let row = row.push(if p.text.is_some() { small("user-trash-symbolic", format!("Remove the instruction for {name}"), Some(Say::DropPage(i))) } else { button::text("Instruction").name(format!("Add an instruction for {name}")).leading_icon(icon::from_name("list-add-symbolic").size(16)).on_press(say(Say::AddPage(i))).into() });
        let field = p.text.as_ref().map(|t| labelled("Your instruction for this page", under(area(Field::Page(i), t, "What to do on this page"), self.fault(&place))));
        card(container(widget::column::with_capacity(2).spacing(s.space_xs).push(row).push_maybe(field)).padding(s.space_s), self.faults.iter().any(|f| f.0 == place).then_some(State::Failed))
    }

    fn view_asks(&self, narrow: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.asks.len() * 2 + 1).spacing(s.space_s);
        for (i, a) in self.asks.iter().enumerate() {
            if i > 0 {
                c = c.push(widget::divider::horizontal::light());
            }
            let n = i + 1;
            let field = text_input("A question to you", &a.question).on_input(move |t| say(Say::Question(i, t))).width(Length::Fill);
            let line = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(field).push(small("user-trash-symbolic", format!("Remove question {n}"), Some(Say::DropAsk(i))));
            let mut q = widget::column::with_capacity(6).spacing(s.space_xs).push(under(line, self.fault(&format!("asks.{i}.question"))));
            if !a.from.key.is_empty() {
                let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(chip(format!("My data: {}", a.from.key.replace('_', " ")))).push(word("The answer is saved there, so I do not ask."));
                c = c.push(q.push(row));
                continue;
            }
            if !a.options.is_empty() {
                q = q.push(tokens(a.options.iter().enumerate().map(|(k, t)| (t.as_str(), format!("Remove the choice {t}"), Say::DropOption(i, k))).collect(), narrow));
            }
            if a.options.len() < MAX_OPTIONS {
                q = q.push(text_input("Another choice, then Enter", &a.option).on_input(move |t| say(Say::Option(i, t))).on_submit(move |_| say(Say::AddOption(i))).width(260.0));
            }
            q = q.push(if a.from.each {
                word("This confirms something in your name, so I ask you each time.")
            } else if a.from.secret {
                word("A secret value: I ask for it when its field is there.")
            } else {
                let r = |name, value: bool| choice(name, a.always == value, say(Say::Always(i, value)));
                let answer = a.always.then(|| text_input("The answer", &a.answer).on_input(move |t| say(Say::Answer(i, t))).width(Length::Fill));
                let row = widget::row::with_capacity(3).spacing(s.space_m).align_y(Alignment::Center).push(r("Ask me each time", false)).push(r("Always answer", true));
                if narrow { widget::column::with_capacity(2).spacing(s.space_xs).push(row).push_maybe(answer).into() } else { row.push_maybe(answer).into() }
            });
            c = c.push(q.push_maybe(self.fault(&format!("asks.{i}.options"))).push_maybe(self.fault(&format!("asks.{i}.answer"))));
        }
        c = c.push(add("Add a question", Some(Say::AddAsk))).push_maybe(self.fault("asks"));
        widget::column::with_capacity(2).spacing(s.space_s).push(word("I ask them together, so that the run does not stop for them later.")).push(c).into()
    }

    /// A step in plain words; open, it shows its fields.
    fn view_step<'a>(&'a self, i: usize, x: &'a Draft, narrow: bool) -> Element<'a, Message> {
        let s = theme::spacing();
        let n = i + 1;
        let place = format!("steps.{i}");
        let bad = self.faults.iter().any(|f| f.0 == place);
        let open = x.open || bad;
        let step = x.step();
        let asks: Vec<&str> = self.asks.iter().map(|a| a.from.name.as_str()).filter(|a| !a.is_empty()).collect();
        let (title, more) = flow::says(&step.action, &step.args);
        let mut c = widget::column::with_capacity(3).spacing(s.space_xs).push(head(format!("{n}. {title}"), None, open));
        if !open {
            c = c.push_maybe((!more.is_empty()).then(|| flow::values(&more, &asks, narrow)));
            c = c.push_maybe((!step.note.is_empty()).then(|| word(short(&flow::plain(&step.note, &asks), 220))));
        }
        let name = if open { format!("Hide the fields of step {n}") } else { format!("Change step {n}: {title}") };
        self.fold(c.into(), name, Say::Fields(Some(i)), open.then(|| self.view_fields(i, x)), bad)
    }

    fn view_fields<'a>(&'a self, i: usize, x: &'a Draft) -> Element<'a, Message> {
        let s = theme::spacing();
        let (n, last) = (i + 1, self.steps.len().saturating_sub(1));
        let known = self.from.actions.iter().position(|a| a.0 == x.action);
        let what = widget::dropdown(&self.actions[..], known, move |k| say(Say::Action(i, k))).width(Length::Fill);
        let mut b = widget::column::with_capacity(x.args.len() + 6).spacing(s.space_s).push_maybe(self.fault(&format!("steps.{i}"))).push(labelled("What I do", what));
        for (k, (name, t)) in x.args.iter().enumerate() {
            b = b.push(labelled(flow::called(name), area(Field::Arg(i, k), t, "")));
        }
        b = b.push(labelled("Note for the model", area(Field::Note(i), &x.note, "What to watch for, or what to do when it fails")));
        let more = known.map_or(&[][..], |k| &self.from.actions[k].1).iter().filter(|a| !x.args.iter().any(|y| y.0 == **a));
        let more: Vec<_> = more.map(|a| button::text(flow::called(a)).name(format!("Add the field {} to step {n}", flow::called(a))).leading_icon(icon::from_name("list-add-symbolic").size(12)).on_press(say(Say::AddArg(i, a.clone()))).into()).collect();
        b = b.push_maybe((!more.is_empty()).then(|| labelled("More fields", widget::flex_row(more).row_spacing(0).column_spacing(s.space_xxs))));
        // What the run knows by then. A click writes it where the cursor is.
        let inputs = self.from.inputs.iter().map(|(name, _)| (crate::start::words(name), format!("<{name}>")));
        let answers = self.asks.iter().filter(|a| !a.from.name.is_empty()).map(|a| (format!("Your answer: {}", a.from.name.replace('_', " ")), format!("<{}>", a.from.name)));
        let before = (1..=i).map(|k| (format!("Found in step {k}"), format!("<from step {k}: what it found>")));
        let puts: Vec<_> = inputs.chain(answers).chain(before).map(|(name, t)| button::standard(name.clone()).name(format!("Write into step {n}: {name}")).on_press(say(Say::Put(i, t))).into()).collect();
        if !puts.is_empty() {
            let l = widget::column::with_capacity(2).spacing(s.space_xs).push(word("Press one, and it is written where the cursor is. The run puts the value in its place.")).push(widget::flex_row(puts).row_spacing(s.space_xxs).column_spacing(s.space_xxs));
            b = b.push(container(labelled("Use something that is known by then", l)).padding(s.space_xs).width(Length::Fill).class(flow::ground()));
        }
        let up = small("go-up-symbolic", format!("Move step {n} up"), (i > 0).then_some(Say::MoveStep(i, true)));
        let down = small("go-down-symbolic", format!("Move step {n} down"), (i < last).then_some(Say::MoveStep(i, false)));
        let remove = button::text("Remove this step").name(format!("Remove step {n}")).leading_icon(icon::from_name("user-trash-symbolic").size(16)).on_press(say(Say::DropStep(i)));
        let foot = widget::row::with_capacity(5).spacing(s.space_xxs).align_y(Alignment::Center).push(up).push(down).push(widget::space().width(Length::Fill)).push(remove).push_maybe(x.open.then(|| button::standard("Close").name(format!("Close step {n}")).on_press(say(Say::Fields(Some(i))))));
        b.push(foot).into()
    }

    fn view_versions(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.versions.len() * 2 + 1).spacing(s.space_xs);
        let shown = if self.all { self.versions.len() } else { FEW_VERSIONS };
        // To go back is a save of its own, so nothing else may be open.
        let clean = self.changed().is_empty() && !self.saving;
        for (i, v) in self.versions.iter().take(shown).enumerate() {
            if i > 0 {
                c = c.push(widget::divider::horizontal::light());
            }
            let by = match v.by.as_str() {
                "claude" => "by Claude",
                "owner" => "by you",
                _ => "by the app",
            };
            let open = self.open.contains(&v.n);
            let words = widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::body(format!("Version {}{}", v.n, if i == 0 { ", used now" } else { "" }))).push(word(format!("{}  ·  {by}  ·  {}", v.what, crate::time::ago(v.t))));
            let mut row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(words);
            if !v.changes.is_empty() {
                row = row.push(button::text(if open { "Hide" } else { "What changed" }).name(format!("What changed in version {}", v.n)).on_press(say(Say::Differs(v.n))));
            }
            row = row.push_maybe((i > 0).then(|| button::standard("Go back").name(format!("Go back to version {}", v.n)).on_press_maybe(clean.then_some(say(Say::Back(v.n))))));
            c = c.push(row);
            if open {
                c = c.push(difference(&v.changes));
            } else if v.changes.is_empty() && !v.first {
                c = c.push(word("No difference to the one before."));
            }
        }
        if self.versions.len() > shown {
            c = c.push(button::text(format!("Show all {}", self.versions.len())).on_press(say(Say::AllVersions)));
        }
        let about = if clean && !self.pages.is_empty() { "Each change is kept. \"Go back\" makes a new version with the old text; what was learned about the pages of the form stays." } else if clean { "Each change is kept. \"Go back\" makes a new version with the old text." } else { "Save or discard first, then you can go back to an older version." };
        c = c.push_maybe((!self.versions_problem.is_empty()).then(|| wrong(format!("The versions cannot be read: {}", self.versions_problem))));
        part("Versions", about, None, c.into())
    }
}

/// The first line of a card that opens.
fn head<'a>(title: String, end: Option<Element<'a, Message>>, open: bool) -> Element<'a, Message> {
    widget::row::with_capacity(3).spacing(theme::spacing().space_s).align_y(Alignment::Center).push(text::heading(title).width(Length::Fill)).push_maybe(end).push(icon::from_name(if open { "go-up-symbolic" } else { "document-edit-symbolic" }).size(16).icon()).into()
}

/// How a text was and how it is now. The signs say it too, not only the colour.
pub fn difference(l: &[(String, String, String)]) -> Element<'_, Message> {
    let s = theme::spacing();
    let mut c = widget::column::with_capacity(l.len()).spacing(s.space_xs);
    let mut before = "";
    for (what, old, new) in l {
        let line = |sign: &'static str, name: &'static str, t: &'_ str, state: State| {
            let style = Container::custom(move |t| container::Style { background: Some(Background::Color(Color { a: 0.13, ..state.colors(t.cosmic()).0 })), border: Border { radius: t.cosmic().radius_s().into(), ..Default::default() }, ..Default::default() });
            let row = widget::row::with_capacity(3).spacing(s.space_xs).push(text::monotext(sign)).push(text::caption(name).width(40.0)).push(widget::selectable_text(t.to_string()).size(13.0).width(Length::Fill));
            Element::from(container(row).padding([s.space_xxxs, s.space_xs]).width(Length::Fill).class(style))
        };
        let b = widget::column::with_capacity(3).spacing(2).push_maybe((what != before).then(|| text::caption_heading(what))).push_maybe((!old.is_empty()).then(|| line("−", "old", old, State::Failed))).push_maybe((!new.is_empty()).then(|| line("+", "new", new, State::Done)));
        c = c.push(b);
        // The same thing several times has one heading.
        before = what;
    }
    container(c).padding([0, 0, s.space_xxs, s.space_s]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(action: &str, args: &[(&str, &str)]) -> Step {
        Step { action: action.into(), args: args.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), note: String::new() }
    }

    #[test]
    fn what_goes_to_the_service_is_what_stands_on_the_page() {
        let from = Shown { title: "Apply".into(), when: "a form".into(), own: vec!["One".into()], pages: vec![ShownPage { mark: "m1".into(), text: "Old".into(), ..ShownPage::default() }, ShownPage { mark: "m2".into(), ..ShownPage::default() }], asks: vec![ShownAsk { name: "day".into(), question: "Which day?".into(), answer: "Friday".into(), ..ShownAsk::default() }], ..Shown::default() };
        let mut e = Edit::new(from);
        assert!(e.changed().is_empty());
        for s in [Say::Title(" Apply now ".into()), Say::Example("Do it".into()), Say::AddOwn, Say::AddOwn, Say::AddPage(1), Say::Always(0, false), Say::AddAsk, Say::Question(1, "Why?".into()), Say::Option(1, "No idea".into())] {
            e.on(s);
        }
        e.own[2] = Text::with_text("Two\n lines");
        e.tidy();
        assert_eq!(e.changed(), ["title", "examples", "instructions", "questions"], "an empty page text is no change");
        let v: serde_json::Value = serde_json::from_str(&e.text_of()).unwrap();
        assert_eq!(v, serde_json::json!({"title": "Apply now", "when": "a form", "examples": ["Do it"], "own": ["One", "Two lines"], "pages": [["m1", "Old"]], "steps": [], "asks": [{"name": "day", "question": "Which day?", "options": [], "answer": ""}, {"name": "", "question": "Why?", "options": ["No idea"], "answer": ""}]}));
        // While it is saved, nothing can be typed that would be lost.
        e.saving = true;
        e.on(Say::Title("x".into()));
        assert_eq!(e.title, " Apply now ");
        e.saving = false;
        e.on(Say::Reset);
        assert!(e.changed().is_empty() && e.title == "Apply");
    }

    #[test]
    fn steps_move_and_keep_what_fits() {
        let actions = [("ask", vec!["question"]), ("web.find", vec!["query", "limit"]), ("web.open", vec!["url", "query"]), ("reply", vec![])].map(|(a, l)| (a.to_string(), l.into_iter().map(String::from).collect())).to_vec();
        let mut e = Edit::new(Shown { steps: vec![step("web.find", &[("query", "<thing>"), ("limit", "3")]), step("reply", &[])], actions, ..Shown::default() });
        e.on(Say::AddStep(1));
        assert_eq!(e.steps.iter().map(|s| s.action.as_str()).collect::<Vec<_>>(), ["web.find", "web.find", "reply"], "the answer stays last");
        e.on(Say::AddArg(1, "limit".into()));
        assert_eq!(e.steps()[1].args.len(), 0, "an empty one does not count");
        e.on(Say::Action(0, 2));
        assert_eq!(e.steps()[0], step("web.open", &[("query", "<thing>")]));
        // A known thing goes where the cursor was; without one, into the first field.
        e.on(Say::Put(1, "<from step 1: a>".into()));
        assert_eq!(e.steps()[1], step("web.find", &[("limit", "<from step 1: a>")]));
        e.faults = vec![("steps.0".into(), "x".into()), ("version".into(), "changed meanwhile".into())];
        assert_eq!(e.elsewhere(), "changed meanwhile");
        // From the page as it was before: nothing happens, and nothing breaks.
        for s in [Say::MoveStep(0, true), Say::MoveStep(2, false), Say::DropStep(9), Say::Fields(Some(9)), Say::AddStep(7), Say::Put(5, "x".into()), Say::DropAsk(0), Say::DropOption(0, 0), Say::DropPage(3), Say::DropExample(1), Say::DropOwn(0)] {
            e.on(s);
        }
        assert!(e.steps.len() == 3 && e.steps[0].action == "web.open");
        e.on(Say::MoveStep(0, false));
        assert!(e.steps[1].action == "web.open" && e.faults.is_empty() && e.changed() == ["steps"]);
        // What points to a step follows it, and says so when it is gone.
        assert_eq!(e.steps()[0], step("web.find", &[("limit", "<from step 2: a>")]));
        e.on(Say::DropStep(1));
        assert_eq!((e.steps()[0].args[0].1.as_str(), e.faults[0].0.as_str()), ("<from step ?: a>", "steps.0"));
        assert!(!e.check());
    }
}
