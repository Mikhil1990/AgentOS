//! The editor of a workflow (part 3 of docs/ui-plan.md). What is typed here stays here until it is saved:
//! nothing that the service sends changes it.

use std::collections::HashSet;

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Container};
use cosmic::widget::{self, button, container, icon, text, text_editor, text_input};
use serde::{Deserialize, Serialize};

use crate::pages::action_word;
use crate::process::{State, badge, card, chip, faint, rail_of, word};
use crate::{App, Message, Page, Task};

/// As the service has them (`workflows::MAX_OWN`, `MAX_TEXT`, `MAX_OPTIONS`).
const MAX_OWN: usize = 5;
const MAX_TEXT: usize = 400;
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

type Text = text_editor::Content<cosmic::Renderer>;

pub struct Ask {
    from: ShownAsk,
    question: String,
    options: Vec<String>,
    /// A choice that is typed and not added yet.
    option: String,
    always: bool,
    answer: String,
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
    steps: Vec<Step>,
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
    saving: bool,
    /// What became of the last save.
    note: String,
}

/// Which text of several lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    When,
    Own(usize),
    Page(usize),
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
    Arg(usize, usize, String),
    AddArg(usize, String),
    Note(usize, String),
    AddStep,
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

fn say(s: Say) -> Message {
    Message::Edit(s)
}

fn plain(t: &Text) -> String {
    t.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Edit {
    pub fn new(from: Shown) -> Edit {
        let ask = |a: &ShownAsk| Ask { from: a.clone(), question: a.question.clone(), options: a.options.clone(), option: String::new(), always: !a.answer.is_empty(), answer: a.answer.clone() };
        let page = |p: &ShownPage| PagePart { from: p.clone(), text: (!p.text.is_empty()).then(|| Text::with_text(&p.text)) };
        let actions = from.actions.iter().map(|(a, _)| if action_word(a) == a { a.clone() } else { format!("{} ({a})", action_word(a)) }).collect();
        Edit { steps: from.steps.clone(), actions, versions: vec![], versions_problem: String::new(), open: HashSet::new(), all: false, faults: from.faults.clone(), saving: false, note: String::new(), title: from.title.clone(), when: Text::with_text(&from.when), examples: from.examples.clone(), example: String::new(), own: from.own.iter().map(|t| Text::with_text(t)).collect(), asks: from.asks.iter().map(ask).collect(), pages: from.pages.iter().map(page).collect(), from }
    }

    fn text(&mut self, f: Field) -> Option<&mut Text> {
        match f {
            Field::When => Some(&mut self.when),
            Field::Own(i) => self.own.get_mut(i),
            Field::Page(i) => self.pages.get_mut(i)?.text.as_mut(),
        }
    }

    /// The parts that are not as they were read, in words.
    fn changed(&self) -> Vec<&'static str> {
        let own: Vec<String> = self.own.iter().map(plain).filter(|t| !t.is_empty()).collect();
        let asks = self.asks.len() != self.from.asks.len() || self.asks.iter().any(|a| a.question != a.from.question || a.options != a.from.options || a.kept() != a.from.answer);
        let pages = self.pages.iter().any(|p| p.text.as_ref().map(plain).unwrap_or_default() != p.from.text);
        let l = [(self.title.trim() != self.from.title, "title"), (plain(&self.when) != self.from.when, "when to use it"), (self.examples != self.from.examples, "examples"), (own != self.from.own, "instructions"), (pages, "pages"), (asks, "questions"), (steps(&self.steps) != steps(&self.from.steps), "steps")];
        l.into_iter().filter(|x| x.0).map(|x| x.1).collect()
    }
}

/// Without the arguments that are left empty.
fn steps(l: &[Step]) -> Vec<Step> {
    l.iter().map(|s| Step { args: s.args.iter().filter(|a| !a.1.trim().is_empty()).map(|(k, v)| (k.clone(), v.trim().to_string())).collect(), note: s.note.trim().into(), ..s.clone() }).collect()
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

    /// For the service (`editor::Edited`).
    fn text_of(&self) -> String {
        let asks: Vec<_> = self.asks.iter().map(|a| serde_json::json!({"name": a.from.name, "question": a.question.trim(), "options": a.options, "answer": a.kept()})).collect();
        let pages: Vec<_> = self.pages.iter().filter_map(|p| Some((p.from.mark.clone(), plain(p.text.as_ref()?)))).collect();
        serde_json::json!({"title": self.title.trim(), "when": plain(&self.when), "examples": self.examples, "asks": asks, "steps": steps(&self.steps), "own": self.own.iter().map(plain).collect::<Vec<_>>(), "pages": pages}).to_string()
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
fn wrong<'a>(why: String) -> Element<'a, Message> {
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
                (self.edit, self.edit_problem) = (None, String::new());
                return Task::batch([self.go(Page::Edit), self.read_edit(name)]);
            }
            Say::Read(r) => match r.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
                Ok(w) => {
                    let w: Shown = w;
                    let mut new = Edit::new(w);
                    // After a save the page stays as it was.
                    if let Some(old) = self.edit.take().filter(|e| e.from.name == new.from.name) {
                        (new.versions, new.note, new.open, new.all) = (old.versions, old.note, old.open, old.all);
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
            Say::Next => return cosmic::iced::widget::operation::focus_next(),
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
            Say::Action(i, _) | Say::AddArg(i, _) | Say::Note(i, _) | Say::DropStep(i) => *i < self.steps.len(),
            Say::Arg(i, k, _) => self.steps.get(*i).is_some_and(|x| *k < x.args.len()),
            Say::MoveStep(i, up) => *i < self.steps.len() && if *up { *i > 0 } else { i + 1 < self.steps.len() },
            _ => true,
        }
    }

    fn on(&mut self, s: Say) {
        // The places of what is wrong would no longer be right.
        if matches!(s, Say::DropExample(_) | Say::DropOwn(_) | Say::DropAsk(_) | Say::DropStep(_) | Say::MoveStep(..) | Say::DropPage(_)) {
            self.faults.clear();
        }
        match s {
            // What is typed now would be lost when the saved text comes back.
            Say::Differs(_) | Say::AllVersions => {}
            _ if self.saving => return,
            // A click that came from the page before it was read again: its place may be gone.
            _ if !self.has(&s) => return,
            _ => {}
        }
        match s {
            Say::Title(t) => self.title = t,
            Say::Text(f, a) => {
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
                }
            }
            Say::Arg(i, k, t) => self.steps[i].args[k].1 = t,
            Say::AddArg(i, name) => self.steps[i].args.push((name, String::new())),
            Say::Note(i, t) => self.steps[i].note = t,
            Say::AddStep => {
                // Before the last one, which gives the answer.
                let at = self.steps.len() - usize::from(self.steps.last().is_some_and(|s| s.action == "reply"));
                let action = self.from.actions.iter().map(|a| a.0.as_str()).find(|a| !["ask", "reply"].contains(a)).unwrap_or("reply");
                self.steps.insert(at, Step { action: action.into(), ..Step::default() });
            }
            Say::DropStep(i) => drop(self.steps.remove(i)),
            Say::MoveStep(i, up) => self.steps.swap(i, if up { i - 1 } else { i + 1 }),
            Say::Reset => {
                let new = Edit::new(self.from.clone());
                let old = std::mem::replace(self, new);
                (self.versions, self.open, self.all) = (old.versions, old.open, old.all);
            }
            Say::Differs(n) => {
                if !self.open.remove(&n) {
                    self.open.insert(n);
                }
            }
            Say::AllVersions => self.all = true,
            Say::Open(_) | Say::Read(_) | Say::Next | Say::Save | Say::Saved(_) | Say::Versions(_) | Say::Back(_) => {}
        }
    }
}

/// A small round button with only an icon; `name` is for the screen reader and the tooltip.
fn small<'a>(sign: &'static str, name: String, to: Option<Say>) -> Element<'a, Message> {
    let b = button::icon(icon::from_name(sign).size(16)).name(name.clone()).padding(6).on_press_maybe(to.map(say));
    widget::tooltip(b, text::caption(name), widget::tooltip::Position::Top).into()
}

/// A word with a cross that takes it away.
/// A long text takes the whole line, so that it leaves room for its button.
fn token<'a>(t: &'a str, name: String, drop: Say, narrow: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    let style = Container::custom(|t| {
        let on = Color::from(t.cosmic().on_bg_color());
        container::Style { text_color: Some(on), icon_color: Some(on), background: Some(Background::Color(Color { a: 0.08, ..on })), border: Border { radius: 14.0.into(), ..Default::default() }, ..Default::default() }
    });
    let x = button::icon(icon::from_name("window-close-symbolic").size(12)).name(name).padding(4).on_press(say(drop));
    container(widget::row::with_capacity(2).spacing(s.space_xxxs).align_y(Alignment::Center).push(text::body(t).width(if t.chars().count() > if narrow { 26 } else { 80 } { Length::Fill } else { Length::Shrink })).push(x)).padding([1, s.space_xxxs, 1, s.space_xs]).class(style).into()
}

/// A text of several lines, and how much of it is used.
fn area<'a>(f: Field, t: &'a Text, hint: &'static str) -> Element<'a, Message> {
    let s = theme::spacing();
    let n = plain(t).chars().count();
    let keys = |k: text_editor::KeyPress| {
        use cosmic::iced::keyboard::{Key, key::Named};
        if k.key == Key::Named(Named::Tab) { Some(text_editor::Binding::Custom(say(Say::Next))) } else { text_editor::Binding::from_key_press(k) }
    };
    let field = text_editor::text_editor(t).placeholder(hint).on_action(move |a| say(Say::Text(f, a))).key_binding(keys).padding([s.space_xxs, s.space_xxs]).size(14.0).height(Length::Shrink).min_height(20.0).style(paper);
    let used = (n > MAX_TEXT * 3 / 4).then(|| word(if n > MAX_TEXT { format!("{n} of {MAX_TEXT} characters: too long") } else { format!("{n} of {MAX_TEXT} characters") }));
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
pub fn choice<'a>(name: &'static str, on: bool, pick: Message) -> Element<'a, Message> {
    let s = theme::spacing();
    let mark = icon::from_name(if on { "radio-checked-symbolic" } else { "radio-symbolic" }).size(16);
    let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(mark).push(text::body(name));
    button::custom(row).padding([s.space_xxxs, s.space_xxs]).class(theme::Button::Icon).name(format!("{name}{}", if on { ", chosen" } else { "" })).on_press(pick).into()
}

/// A round mark with a number; strong when there is something of the owner behind it.
fn number<'a>(n: usize, strong: bool) -> Element<'a, Message> {
    let style = Container::custom(move |t| {
        let (bg, on) = if strong { State::Running } else { State::NotYet }.colors(t.cosmic());
        container::Style { text_color: Some(on), background: Some(Background::Color(bg)), border: Border { radius: 99.0.into(), ..Default::default() }, ..Default::default() }
    });
    container(text::caption_heading(n.to_string())).center(Length::Fixed(28.0)).class(style).into()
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
        let title = widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::title4(&f.title)).push(word(about));
        let head = widget::row::with_capacity(4).spacing(s.space_s).align_y(Alignment::Center);
        let buttons = |r: widget::Row<'static, Message, cosmic::Theme>| r.push(badge(state, name)).push(runs).push(run);
        let head: Element<'_, Message> = if self.core.is_condensed() { widget::column::with_capacity(2).spacing(s.space_xs).push(title).push(buttons(head)).into() } else { widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(title).push(buttons(head)).into() };
        let c = c.push(head).push(e.view_what(self.core.is_condensed())).push(e.view_own()).push_maybe((!e.pages.is_empty()).then(|| e.view_pages())).push(e.view_asks(self.core.is_condensed())).push_maybe((!e.from.actions.is_empty()).then(|| e.view_steps(self.core.is_condensed()))).push_maybe((!e.versions.is_empty()).then(|| e.view_versions())).push_maybe((!e.versions_problem.is_empty()).then(|| wrong(format!("The versions cannot be read: {}", e.versions_problem))));
        c.into()
    }

    /// Below the editor: what is not saved yet.
    pub fn view_edit_box(&self) -> Option<Element<'_, Message>> {
        let s = theme::spacing();
        let e = self.edit.as_ref()?;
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
    fn view_what(&self, narrow: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let title = text_input("A few words", &self.title).on_input(|t| say(Say::Title(t))).width(Length::Fill);
        let tokens: Vec<Element<'_, Message>> = self.examples.iter().enumerate().map(|(i, t)| token(t, format!("Remove the example {t}"), Say::DropExample(i), narrow)).collect();
        let more = (self.examples.len() < MAX_EXAMPLES).then(|| text_input("Another request of this kind, then Enter", &self.example).on_input(|t| say(Say::Example(t))).on_submit(|_| say(Say::AddExample)).width(Length::Fill));
        let examples = widget::column::with_capacity(2).spacing(s.space_xs).push_maybe((!tokens.is_empty()).then(|| widget::flex_row(tokens).row_spacing(s.space_xxs).column_spacing(s.space_xxs))).push_maybe(more).push_maybe(self.fault("examples")).extend((0..self.examples.len()).filter_map(|i| self.fault(&format!("examples.{i}"))));
        let c = widget::column::with_capacity(3).spacing(s.space_s).push(labelled("Title", under(title, self.fault("title")))).push(labelled("When to use it", under(area(Field::When, &self.when, "For which requests it is, and for which not"), self.fault("when")))).push(labelled("Examples", examples));
        part("What it is for", "The model on this computer reads this to find the right workflow for a request.", None, c.into())
    }

    fn view_own(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.own.len() + 2).spacing(s.space_xs);
        for (i, t) in self.own.iter().enumerate() {
            let row = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center);
            c = c.push(row.push(number(i + 1, true)).push(under(area(Field::Own(i), t, "Such as: write all dates as day, month, year"), self.fault(&format!("own.{i}")))).push(small("user-trash-symbolic", format!("Remove instruction {}", i + 1), Some(Say::DropOwn(i)))));
        }
        c = c.push(add("Add an instruction", (self.own.len() < MAX_OWN).then_some(Say::AddOwn))).push_maybe(self.fault("own"));
        let end = word(format!("{} of {MAX_OWN}", self.own.len()));
        part("Your instructions", "The model gets them in every run, in your words. They switch off no question: I still ask before I send, confirm or change something, and about visa, pay and health. In a run with Claude they go to Anthropic.", Some(end), c.into())
    }

    fn view_pages(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(self.pages.len());
        for (i, p) in self.pages.iter().enumerate() {
            let name = if p.from.heading.is_empty() { format!("Page {}", i + 1) } else { p.from.heading.clone() };
            let has = p.text.is_some();
            let mut head = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(text::body(name.clone()).width(Length::Fill));
            head = head.push_maybe(p.from.sends.then(|| badge(State::Waits, "Asks you before it sends")));
            head = head.push(if has { small("user-trash-symbolic", format!("Remove the instruction for {name}"), Some(Say::DropPage(i))) } else { small("list-add-symbolic", format!("Add an instruction for {name}"), Some(Say::AddPage(i))) });
            let body = widget::column::with_capacity(2).spacing(s.space_xxs).push(head).push_maybe(p.text.as_ref().map(|t| under(area(Field::Page(i), t, "What to do on this page"), self.fault(&format!("pages.{}", p.from.mark)))));
            c = c.push(rail_of(number(i + 1, has), State::NotYet, (i > 0).then_some(State::NotYet), i + 1 == self.pages.len(), container(body).padding([10, 0, 0, 0]).into()));
        }
        part("Pages of the form", "An instruction for one page reaches the model only when that page is open.", None, c.into())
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
            let mut choices: Vec<Element<'_, Message>> = a.options.iter().enumerate().map(|(k, t)| token(t, format!("Remove the choice {t}"), Say::DropOption(i, k), narrow)).collect();
            if a.options.len() < MAX_OPTIONS {
                choices.push(text_input("Another choice, then Enter", &a.option).on_input(move |t| say(Say::Option(i, t))).on_submit(move |_| say(Say::AddOption(i))).width(220.0).into());
            }
            q = q.push(widget::flex_row(choices).row_spacing(s.space_xxs).column_spacing(s.space_xxs).align_items(Alignment::Center));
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
        part("Questions before the start", "I ask them together, so that the run does not stop for them later.", None, c.into())
    }

    fn view_steps(&self, narrow: bool) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut steps = widget::column::with_capacity(self.steps.len());
        let last = self.steps.len().saturating_sub(1);
        for (i, x) in self.steps.iter().enumerate() {
            let n = i + 1;
            let known = self.from.actions.iter().position(|a| a.0 == x.action);
            let what = widget::dropdown(&self.actions[..], known, move |k| say(Say::Action(i, k))).width(Length::Fill);
            let up = small("go-up-symbolic", format!("Move step {n} up"), (i > 0).then_some(Say::MoveStep(i, true)));
            let down = small("go-down-symbolic", format!("Move step {n} down"), (i < last).then_some(Say::MoveStep(i, false)));
            let head = widget::row::with_capacity(4).spacing(s.space_xxs).align_y(Alignment::Center).push(what).push(up).push(down).push(small("user-trash-symbolic", format!("Remove step {n}"), Some(Say::DropStep(i))));
            let mut b = widget::column::with_capacity(x.args.len() + 4).spacing(s.space_xs).push(head);
            for (k, (name, value)) in x.args.iter().enumerate() {
                let field = text_input("", value).on_input(move |t| say(Say::Arg(i, k, t))).width(Length::Fill);
                b = b.push(line(name.replace('_', " "), field, narrow));
            }
            b = b.push(line("note".into(), text_input("What to look for, or what to do when it fails", &x.note).on_input(move |t| say(Say::Note(i, t))).width(Length::Fill), narrow));
            let more = known.map_or(&[][..], |k| &self.from.actions[k].1).iter().filter(|a| !x.args.iter().any(|y| y.0 == **a));
            let more: Vec<_> = more.map(|a| button::text(a.replace('_', " ")).name(format!("Add {a} to step {n}")).leading_icon(icon::from_name("list-add-symbolic").size(12)).on_press(say(Say::AddArg(i, a.clone()))).into()).collect();
            b = b.push_maybe((!more.is_empty()).then(|| widget::flex_row(more).row_spacing(0).column_spacing(s.space_xxs))).push_maybe(self.fault(&format!("steps.{i}")));
            let b = container(b).padding([0, 0, s.space_s, 0]);
            steps = steps.push(rail_of(number(n, true), State::NotYet, (i > 0).then_some(State::NotYet), i == last, b.into()));
        }
        let mut c = widget::column::with_capacity(8).spacing(s.space_s).push(steps);
        c = c.push(add("Add a step", (self.steps.len() < MAX_STEPS).then_some(Say::AddStep))).push_maybe(self.fault("steps"));
        let names: Vec<String> = self.from.inputs.iter().map(|(n, about)| if about.is_empty() { format!("<{n}>") } else { format!("<{n}>: {about}") }).chain(self.asks.iter().filter(|a| !a.from.name.is_empty()).map(|a| format!("<{}>: the answer to \"{}\"", a.from.name, a.question))).collect();
        c = c.push(widget::divider::horizontal::light()).push(word("In a field you can write these. The run puts the value in their place:"));
        c = names.into_iter().fold(c, |c, n| c.push(text::caption(n))).push(text::caption("<from step 1: the address>: something that an earlier step found"));
        part("Steps", "The model does them in this order. It can leave one out when it is not needed.", Some(word(format!("{} of {MAX_STEPS}", self.steps.len()))), c.into())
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
        part("Versions", about, None, c.into())
    }
}

/// A name and its field; in a narrow window one below the other.
fn line<'a>(name: String, field: impl Into<Element<'a, Message>>, narrow: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    if narrow {
        widget::column::with_capacity(2).push(text::caption(name)).push(field).into()
    } else {
        widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(text::caption(name).width(84.0)).push(field).into()
    }
}

/// How a text was and how it is now. The signs say it too, not only the colour.
fn difference(l: &[(String, String, String)]) -> Element<'_, Message> {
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
        e.on(Say::AddStep);
        assert_eq!(e.steps.iter().map(|s| s.action.as_str()).collect::<Vec<_>>(), ["web.find", "web.find", "reply"], "the answer stays last");
        e.on(Say::AddArg(1, "limit".into()));
        assert_eq!(steps(&e.steps)[1].args.len(), 0, "an empty one does not count");
        e.on(Say::Action(0, 2));
        assert_eq!(e.steps[0], step("web.open", &[("query", "<thing>")]));
        e.faults = vec![("steps.0".into(), "x".into()), ("version".into(), "changed meanwhile".into())];
        assert_eq!(e.elsewhere(), "changed meanwhile");
        // From the page as it was before: nothing happens, and nothing breaks.
        for s in [Say::MoveStep(0, true), Say::MoveStep(2, false), Say::DropStep(9), Say::Arg(0, 9, "x".into()), Say::DropAsk(0), Say::DropOption(0, 0), Say::DropPage(3), Say::DropExample(1), Say::DropOwn(0)] {
            e.on(s);
        }
        assert!(e.steps.len() == 3 && e.steps[0].action == "web.open");
        e.on(Say::MoveStep(0, false));
        assert!(e.steps[1].action == "web.open" && e.faults.is_empty() && e.changed() == ["steps"]);
    }
}
