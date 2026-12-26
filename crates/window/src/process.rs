//! The Process tab: what a run did, page by page, where it is now, and where it got stuck (part 2 of
//! docs/ui-plan.md). The service gives the run as JSON (D107); nothing is worked out twice.

use std::collections::HashMap;

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Button, Container};
use cosmic::widget::{self, button, container, icon, selectable_text, text};
use serde::Deserialize;

use crate::pages::action_word;
use crate::request::Entry;
use crate::{App, Message, art, flow, short, time};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Run {
    /// The name of the saved workflow; empty = none was used.
    pub workflow: String,
    pub version: i64,
    pub claude: bool,
    pub start: i64,
    pub end: i64,
    pub seconds: f64,
    pub waited: f64,
    pub questions: i64,
    pub approvals: i64,
    pub refusals: i64,
    pub kind: String,
    pub stuck: Option<Stuck>,
    pub steps: Vec<Step>,
    pub corrections: Vec<Correction>,
    pub title: String,
    pub nth: i64,
    pub ahead: Vec<Ahead>,
}

impl Run {
    pub fn read(t: &str) -> Result<Run, String> {
        let mut r: Run = serde_json::from_str(t).map_err(|e| e.to_string())?;
        name_all(&mut r.steps);
        Ok(r)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Stuck {
    pub call: i64,
    pub page: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Step {
    pub call: i64,
    pub seconds: f64,
    pub page: String,
    pub action: String,
    pub args: String,
    pub result: String,
    pub error: String,
    pub who: String,
    pub policy: String,
    pub thinking: String,
    /// What it asked the user, with the answers.
    pub asked: Vec<(String, String)>,
    /// What the elements in its arguments are called on the page that was open then. Worked out once by `Run::read`.
    #[serde(skip)]
    names: HashMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Correction {
    pub kind: String,
    pub what: String,
    pub said: String,
    /// Only of what the user said to a run that was stuck: its number, the mark of the page, and whether the user
    /// was asked to remember it.
    pub n: i64,
    pub mark: String,
    pub kept: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ahead {
    pub page: String,
    pub sends: bool,
}

/// How far a part of the run is. Always shown as icon and word, never by colour alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Done,
    Running,
    Waits,
    Failed,
    NotYet,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::Done => "Done",
            State::Running => "Running",
            State::Waits => "Waits for you",
            State::Failed => "Stuck here",
            State::NotYet => "Not yet",
        }
    }
    fn icon(self) -> &'static str {
        match self {
            State::Done => "object-select-symbolic",
            State::Running => "media-playback-start-symbolic",
            State::Waits => "dialog-question-symbolic",
            State::Failed => "dialog-warning-symbolic",
            State::NotYet => "content-loading-symbolic",
        }
    }
    /// The colour of its mark, and the colour on it.
    pub fn colors(self, t: &cosmic::cosmic_theme::Theme) -> (Color, Color) {
        let (a, b) = match self {
            State::Done => (t.success_color(), t.on_success_color()),
            State::Running => (t.accent_color(), t.on_accent_color()),
            State::Waits => (t.warning_color(), t.on_warning_color()),
            State::Failed => (t.destructive_color(), t.on_destructive_color()),
            State::NotYet => return (faint(t, 0.18), faint(t, 0.7)),
        };
        (a.into(), b.into())
    }
}

/// The text colour of the page, so strong.
pub fn faint(t: &cosmic::cosmic_theme::Theme, a: f32) -> Color {
    Color { a, ..Color::from(t.on_bg_color()) }
}

/// Steps that follow one another on the same page.
struct Part {
    title: String,
    state: State,
    /// From, to (not with it).
    steps: (usize, usize),
}

fn parts(r: &Run, over: bool, waits: bool) -> Vec<Part> {
    let pages = r.steps.iter().any(|s| !s.page.is_empty());
    let mut l: Vec<Part> = Vec::new();
    for (i, s) in r.steps.iter().enumerate() {
        // Without web pages each step stands alone.
        match l.last_mut() {
            // A turn without a call, as one that still thinks, belongs to the page before it.
            Some(p) if pages && (s.action.is_empty() || r.steps[p.steps.0].page == s.page) => p.steps.1 = i + 1,
            _ => {
                let title = match () {
                    _ if !pages => did(s),
                    _ if !s.page.is_empty() => s.page.clone(),
                    _ if l.is_empty() => "Get ready".into(),
                    _ if s.action == "reply" => "Give the answer".into(),
                    _ => "Between the pages".into(),
                };
                l.push(Part { title, state: State::Done, steps: (i, i + 1) });
            }
        }
    }
    let n = l.len();
    for (k, p) in l.iter_mut().enumerate() {
        let here = r.stuck.as_ref().is_some_and(|x| r.steps[p.steps.0..p.steps.1].iter().any(|s| s.call == x.call));
        p.state = match () {
            _ if here => State::Failed,
            _ if !over && k + 1 == n => if waits { State::Waits } else { State::Running },
            _ => State::Done,
        };
    }
    l
}

/// The result of a call as data, if it is that.
fn data(s: &Step) -> serde_json::Value {
    let t = s.result.trim().trim_start_matches("<result>").trim_end_matches("</result>");
    serde_json::from_str(t).unwrap_or_default()
}

/// Finds what the elements are called: a model writes only their handles. A browser gives the same handles again
/// on the next page, so each step gets the names of the page that was read last before it.
fn name_all(steps: &mut [Step]) {
    let mut known: HashMap<String, String> = HashMap::new();
    for s in steps {
        let mut used: Vec<String> = arg(s, "fields").lines().filter_map(|l| Some(l.split_once('=')?.0.trim().to_string())).collect();
        used.push(arg(s, "element"));
        s.names = used.into_iter().filter_map(|h| known.get(&h).cloned().map(|n| (h, n))).collect();
        for row in data(s)["data"].as_array().into_iter().flatten() {
            if let (Some(h), Some(t)) = (row["handle"].as_str(), row["label"].as_str()) {
                known.insert(h.to_string(), t.trim_end_matches([' ', '*', ':']).to_string());
            }
        }
    }
}

fn arg(s: &Step, name: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(&s.args).unwrap_or_default();
    match &v[name] {
        serde_json::Value::String(t) => t.clone(),
        serde_json::Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// The fields of one `page.fill`: label and value. A value of My data shows only its key.
fn fields(s: &Step) -> Vec<(String, String)> {
    if s.action != "page.fill" {
        return Vec::new();
    }
    let line = |l: &str| l.split_once('=').map(|(h, v)| (s.names.get(h.trim()).cloned().unwrap_or_else(|| "A field".into()), v.trim().to_string()));
    arg(s, "fields").lines().filter_map(line).collect()
}

pub fn many(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// One step in words.
fn did(s: &Step) -> String {
    let button = s.names.get(&arg(s, "element"));
    match s.action.as_str() {
        "" if s.error.is_empty() => "Think about the next step".into(),
        "" => "No step that could be read".into(),
        "web.open" => "Open the page".into(),
        "tabs.get" => "Read the page".into(),
        "page.fill" => format!("Fill {}", many(fields(s).len(), "field")),
        "page.click" => button.map_or("Press a button".into(), |b| format!("Press \"{b}\"")),
        "ask" => "Ask you".into(),
        "vault.get" => "Look into My data".into(),
        "reply" => "Give the answer".into(),
        a => action_word(a).to_string(),
    }
}

/// What a page came to, in one line.
fn about(steps: &[Step]) -> String {
    let good = |a: &str| steps.iter().filter(|s| s.action == a && s.error.is_empty()).collect::<Vec<_>>();
    // Of a call that failed, the fields that it does not name are filled.
    let mut filled = std::collections::HashSet::new();
    for s in steps.iter().filter(|s| s.action == "page.fill" && (s.error.is_empty() || !data(s)["data"].is_null())) {
        let v = data(s);
        let bad: Vec<&str> = v["data"].as_array().into_iter().flatten().filter(|r| r["problem"].is_string()).filter_map(|r| r["label"].as_str()).map(|l| l.trim_end_matches([' ', '*', ':'])).collect();
        filled.extend(fields(s).into_iter().map(|f| f.0).filter(|l| !bad.contains(&l.as_str())));
    }
    let mut l = Vec::new();
    if !filled.is_empty() {
        l.push(format!("{} filled", many(filled.len(), "field")));
    }
    let asked = good("ask").len();
    if asked > 0 {
        l.push(many(asked, "question"));
    }
    if let Some(b) = good("page.click").last().and_then(|s| s.names.get(&arg(s, "element"))) {
        l.push(format!("pressed \"{b}\""));
    }
    if l.is_empty() {
        l.push(many(steps.len(), "step"));
    }
    l.join("  ·  ")
}

/// Why a step did not work, in the words of the service.
fn trouble(s: &Step) -> String {
    let v = data(s);
    let l: Vec<String> = v["data"].as_array().into_iter().flatten().filter_map(|r| Some(format!("{}: {}", r["label"].as_str().unwrap_or("A field").trim_end_matches([' ', '*', ':']), r["problem"].as_str()?))).collect();
    match (l.is_empty(), v["hint"].as_str()) {
        (false, _) => l.join("\n"),
        (_, Some(h)) => h.to_string(),
        _ => s.error.clone(),
    }
}

/// Who decided a step, when it was not the model alone.
fn who(s: &Step) -> Option<&'static str> {
    match s.who.as_str() {
        "owner" if s.policy.starts_with("ask: yes") => Some("you said yes"),
        "owner" if s.action == "ask" => Some("you answered"),
        "owner" => Some("you said no"),
        "app" => Some("held back by the app"),
        _ => None,
    }
}

pub fn word<'a>(t: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    text::caption(t).class(theme::Text::Custom(|t| cosmic::iced::widget::text::Style { color: Some(faint(t.cosmic(), 0.72)), ..Default::default() })).into()
}

/// A round mark with the icon of the state.
fn dot<'a>(state: State, size: u16) -> Element<'a, Message> {
    let style = Container::custom(move |t| {
        let (bg, on) = state.colors(t.cosmic());
        container::Style { icon_color: Some(on), text_color: Some(on), background: Some(Background::Color(bg)), border: Border { radius: 99.0.into(), ..Default::default() }, ..Default::default() }
    });
    container(icon::from_name(state.icon()).size(size / 2 + 2).icon()).center(Length::Fixed(f32::from(size))).class(style).into()
}

/// The state as a small label, tinted with its colour.
pub fn badge<'a>(state: State, name: &'a str) -> Element<'a, Message> {
    let s = theme::spacing();
    let style = Container::custom(move |t| {
        let c = state.colors(t.cosmic()).0;
        let on = Color::from(t.cosmic().on_bg_color());
        let a = if state == State::NotYet { 0.1 } else { 0.22 };
        container::Style { icon_color: Some(on), text_color: Some(on), background: Some(Background::Color(Color { a, ..c })), border: Border { radius: 99.0.into(), width: 1.0, color: Color { a: a * 2.0, ..c } }, ..Default::default() }
    });
    let row = widget::row::with_capacity(2).spacing(s.space_xxs).align_y(Alignment::Center).push(icon::from_name(state.icon()).size(12).icon()).push(text::caption_heading(name));
    container(row).padding([s.space_xxxs, s.space_xs]).class(style).into()
}

/// The look of a card; a state gives it a frame of its colour.
pub fn surface<'a>(frame: Option<State>) -> Container<'a> {
    Container::custom(move |t| {
        let c = t.cosmic();
        let (color, width) = match frame {
            Some(s) => (Color { a: 0.75, ..s.colors(c).0 }, 1.5),
            None => (faint(c, 0.1), 1.0),
        };
        let back = if c.is_dark { c.primary_component_color() } else { c.primary_container_color() };
        container::Style { text_color: Some(c.on_primary_component_color().into()), icon_color: Some(c.on_primary_component_color().into()), background: Some(Background::Color(back.into())), border: Border { radius: c.corner_radii.radius_m.into(), width, color }, ..Default::default() }
    })
}

pub fn card<'a>(c: impl Into<Element<'a, Message>>, frame: Option<State>) -> Element<'a, Message> {
    container(c).width(Length::Fill).class(surface(frame)).into()
}

/// The two tabs of a request.
pub fn tabs<'a>(i: usize, process: bool) -> Element<'a, Message> {
    let row = widget::row::with_capacity(2).spacing(theme::spacing().space_xxs).push(flow::tab("Answer", None, !process, Message::Tab(i, false))).push(flow::tab("Process", None, process, Message::Tab(i, true)));
    widget::column::with_capacity(2).push(row).push(widget::divider::horizontal::default()).into()
}

/// The way at a glance: a mark for each part, with its name below. `None` = there is no room for the names.
fn track<'a>(l: &[(String, State)], narrow: bool) -> Option<Element<'a, Message>> {
    if narrow || !(2..=8).contains(&l.len()) {
        return None;
    }
    let line = |state: Option<State>| {
        container(widget::space()).width(Length::Fill).height(3.0).class(Container::custom(move |t| {
            let color = state.map(|s| if s == State::Done { s.colors(t.cosmic()).0 } else { faint(t.cosmic(), 0.18) });
            container::Style { background: color.map(Background::Color), ..Default::default() }
        }))
    };
    let mut row = widget::row::with_capacity(l.len());
    for (i, (name, state)) in l.iter().enumerate() {
        // A piece of the line has the colour of the part that it leaves.
        let marks = widget::row::with_capacity(3).align_y(Alignment::Center).push(line(i.checked_sub(1).map(|k| l[k].1))).push(dot(*state, 28)).push(line((i + 1 < l.len()).then_some(*state)));
        let name = short(name, 34);
        let name = if *state == State::Done || *state == State::NotYet { text::caption(name) } else { text::caption_heading(name) }.align_x(Alignment::Center);
        let name = container(name).center_x(Length::Fill).padding([0, 4]);
        row = row.push(widget::column::with_capacity(2).spacing(theme::spacing().space_xxs).align_x(Alignment::Center).width(Length::Fill).push(marks).push(name));
    }
    Some(row.into())
}

impl App {
    pub fn view_process<'a>(&'a self, i: usize, e: &'a Entry, now: Option<Element<'a, Message>>) -> Element<'a, Message> {
        let s = theme::spacing();
        let Some(r) = &e.run else {
            let t = text::body(if e.run_problem.is_empty() { "Reading the steps".into() } else { format!("The steps cannot be read: {}", e.run_problem) });
            return widget::column::with_capacity(2).spacing(s.space_s).push(t).push_maybe(now).into();
        };
        let over = e.end.is_some();
        let list = parts(r, over, self.needs_user(e));
        let mut c = widget::column::with_capacity(list.len() + r.ahead.len() + 2).push(self.view_sum(r, e, &list)).push_maybe(now.map(|n| container(n).padding([s.space_s, 0, 0, 0]))).push(widget::space::vertical().height(s.space_m));
        let last = list.len() + r.ahead.len();
        for (k, p) in list.iter().enumerate() {
            c = c.push(rail(p.state, k.checked_sub(1).map(|b| list[b].state), k + 1 == last, view_part(i, k, r, p, e.parts.contains(&k))));
        }
        for (k, a) in r.ahead.iter().enumerate() {
            let t = widget::row::with_capacity(2).align_y(Alignment::Center).push(widget::column::with_capacity(2).width(Length::Fill).push(faded(if a.page.is_empty() { "One more page" } else { &a.page })).push(word(if a.sends { "Asks you before it sends" } else { "Known from last time" }))).push(badge(State::NotYet, State::NotYet.word()));
            c = c.push(rail(State::NotYet, if k > 0 { Some(State::NotYet) } else { list.last().map(|p| p.state) }, list.len() + k + 1 == last, container(t).padding([s.space_xs, s.space_s]).width(Length::Fill).into()));
        }
        c.into()
    }

    /// The run in numbers, and where it got stuck.
    fn view_sum<'a>(&'a self, r: &'a Run, e: &'a Entry, list: &[Part]) -> Element<'a, Message> {
        let s = theme::spacing();
        let state = match () {
            _ if e.end.is_none() => if self.needs_user(e) { State::Waits } else { State::Running },
            _ if r.stuck.is_some() => State::Failed,
            _ => State::Done,
        };
        let mut l = Vec::new();
        if r.nth > 0 {
            l.push(format!("Run {}", r.nth));
        }
        if r.version > 0 {
            l.push(format!("Version {}", r.version));
        }
        l.push(if r.claude { "With Claude" } else { "On this computer" }.into());
        l.push(time::ago(r.start));
        let title = widget::column::with_capacity(2).spacing(s.space_xxxs).width(Length::Fill).push(text::title4(if r.title.is_empty() { "Without a saved workflow" } else { &r.title })).push(word(l.join("  ·  ")));
        let head = widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(art::tile("workflows", 40.0)).push(title).push(badge(state, if state == State::Failed { "Stuck" } else { state.word() }));
        // The whole way at once: names under the marks, or only a piece for each part when there is no room.
        let all: Vec<(String, State)> = list.iter().map(|p| (p.title.clone(), p.state)).chain(r.ahead.iter().map(|a| (if a.page.is_empty() { "One more page".into() } else { a.page.clone() }, State::NotYet))).collect();
        let bar = track(&all, self.core.is_condensed()).unwrap_or_else(|| {
            let piece = |p: State| container(widget::space()).width(Length::Fill).height(8.0).class(Container::custom(move |t| container::Style { background: Some(Background::Color(p.colors(t.cosmic()).0)), border: Border { radius: 4.0.into(), ..Default::default() }, ..Default::default() })).into();
            widget::row::with_children(all.iter().map(|p| piece(p.1)).collect::<Vec<_>>()).spacing(4).into()
        });
        let pages = list.iter().filter(|p| !r.steps[p.steps.0].page.is_empty()).count();
        let done = list.iter().filter(|p| p.state == State::Done && !r.steps[p.steps.0].page.is_empty()).count();
        let mut tiles: Vec<Element<'a, Message>> = Vec::new();
        if pages > 0 {
            tiles.push(tile(format!("{done} of {}", pages + r.ahead.len()), "pages done"));
        }
        tiles.push(tile(r.steps.len().to_string(), if r.steps.len() == 1 { "step" } else { "steps" }));
        // The run history shows the same number: the wait for the user says nothing about the work.
        let (worked, waited) = if e.end.is_some() { ((r.seconds - r.waited).max(0.0), r.waited) } else { (e.started.elapsed().as_secs_f64(), 0.0) };
        tiles.push(tile(time::span(worked), if waited >= 1.0 { format!("work, and {} waiting for you", time::span(waited)) } else { "work".into() }));
        tiles.push(tile(r.questions.to_string(), if r.questions == 1 { "question" } else { "questions" }));
        tiles.push(tile(r.approvals.to_string(), if r.approvals == 1 { "approval" } else { "approvals" }));
        let stuck = r.stuck.as_ref().map(|x| {
            let at = if x.page.is_empty() { String::new() } else { format!(" at \"{}\"", x.page) };
            let why = r.steps.iter().find(|s| s.call == x.call && !s.error.is_empty()).map(trouble);
            let words = widget::column::with_capacity(2).spacing(s.space_xxxs).push(text::heading(format!("{}{at}: {}", if e.end.is_none() { "Stuck" } else { "Stopped" }, x.why))).push_maybe(why.map(|w| selectable_text(w).size(14.0)));
            let style = Container::custom(|t| {
                let c = State::Failed.colors(t.cosmic()).0;
                container::Style { background: Some(Background::Color(Color { a: 0.1, ..c })), border: Border { radius: t.cosmic().corner_radii.radius_s.into(), width: 1.0, color: Color { a: 0.4, ..c } }, ..Default::default() }
            });
            container(widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(dot(State::Failed, 28)).push(words.width(Length::Fill))).padding(s.space_xs).width(Length::Fill).class(style)
        });
        let tiles = widget::flex_row(tiles).row_spacing(s.space_xs).column_spacing(s.space_l);
        card(container(widget::column::with_capacity(5).spacing(s.space_s).push(head).push(bar).push_maybe(stuck).push(tiles)).padding(s.space_s), None)
    }
}

pub fn tile<'a>(n: String, what: impl Into<std::borrow::Cow<'a, str>> + 'a) -> Element<'a, Message> {
    widget::column::with_capacity(2).push(text::title3(n)).push(word(what)).into()
}

fn faded<'a>(t: &'a str) -> Element<'a, Message> {
    text::body(t).class(theme::Text::Custom(|t| cosmic::iced::widget::text::Style { color: Some(faint(t.cosmic(), 0.6)), ..Default::default() })).into()
}

/// The mark and the line to the next one, beside a card.
fn rail<'a>(state: State, before: Option<State>, last: bool, c: Element<'a, Message>) -> Element<'a, Message> {
    let s = theme::spacing();
    // Each piece of the line has the colour of the mark above it.
    let line = |from: Option<State>, height: Length| {
        container(widget::space()).width(2.0).height(height).class(Container::custom(move |t| {
            let color = from.map(|f| if f == State::Done { Color { a: 0.55, ..f.colors(t.cosmic()).0 } } else { faint(t.cosmic(), 0.18) });
            container::Style { background: color.map(Background::Color), ..Default::default() }
        }))
    };
    let side = widget::column::with_capacity(3).align_x(Alignment::Center).width(28.0).push(line(before, Length::Fixed(12.0))).push(dot(state, 28)).push(line((!last).then_some(state), Length::Fill)).height(Length::Fill);
    // As high as the card beside it.
    widget::row::with_capacity(2).spacing(s.space_s).push(side).push(container(c).padding([0, 0, s.space_xs, 0]).width(Length::Fill)).height(Length::Shrink).into()
}

/// One page of the run. It opens to each step.
fn view_part<'a>(i: usize, k: usize, r: &'a Run, p: &Part, turned: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    let steps = &r.steps[p.steps.0..p.steps.1];
    // What needs a look is open from the start.
    let open = turned != (p.state == State::Failed);
    let secs: f64 = steps.iter().map(|s| s.seconds.max(0.0)).sum();
    let tried = steps.iter().filter(|s| !s.error.is_empty()).count();
    let mut line = about(steps);
    if tried > 0 && p.state != State::Failed {
        line += &format!("  ·  {} did not work at first", many(tried, "step"));
    }
    // Of a page, its web page; else what the step does.
    let sign = if p.title == "Get ready" { "start" } else if steps[0].page.is_empty() { &steps[0].action } else { "web" };
    let head = widget::row::with_capacity(5)
        .spacing(s.space_s)
        .align_y(Alignment::Center)
        .push(art::step(sign, 32.0))
        .push(widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::heading(p.title.clone())).push(word(line)))
        .push_maybe((secs > 0.0 || p.state == State::Done).then(|| word(time::span(secs))))
        .push_maybe((p.state != State::Done).then(|| badge(p.state, p.state.word())))
        .push(icon::from_name(if open { "go-up-symbolic" } else { "go-down-symbolic" }).size(16).icon());
    let name = format!("{}: {}. {}", p.title, p.state.word(), if open { "Hide the steps" } else { "Show the steps" });
    let head = button::custom(head).name(name).class(Button::ListItem(theme::active().cosmic().corner_radii.radius_m)).padding([s.space_xs, s.space_s]).width(Length::Fill).on_press(Message::Part(i, k));
    let mut c = widget::column::with_capacity(2).push(head);
    if open {
        let mut l = widget::column::with_capacity(steps.len()).spacing(s.space_s);
        for step in steps {
            l = l.push(view_step(step));
        }
        c = c.push(widget::divider::horizontal::light()).push(container(l).padding(s.space_s));
    }
    card(c, (p.state != State::Done).then_some(p.state))
}

fn view_step<'a>(step: &'a Step) -> Element<'a, Message> {
    let s = theme::spacing();
    let bad = !step.error.is_empty();
    let state = if bad { State::Failed } else if step.seconds < 0.0 { State::Running } else { State::Done };
    let mut head = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(text::body(did(step)));
    head = head.push(container(word(who(step).unwrap_or_default())).width(Length::Fill)).push_maybe((step.seconds >= 0.0).then(|| word(time::span(step.seconds))));
    let mut c = widget::column::with_capacity(5).spacing(s.space_xxs).width(Length::Fill).push(head);
    let mut l = fields(step);
    l.extend(others(step));
    if !l.is_empty() {
        let mut t = widget::column::with_capacity(l.len()).spacing(2);
        for (label, value) in l {
            let value: Element<'a, Message> = match value.strip_prefix("vault:") {
                Some(k) => chip(format!("My data: {}", k.replace('_', " "))),
                None => selectable_text(value).size(13.0).into(),
            };
            t = t.push(widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(container(word(label)).width(Length::FillPortion(2))).push(container(value).width(Length::FillPortion(3))));
        }
        c = c.push(t);
    }
    if step.action == "ask" {
        // A question that is still open has no answer yet.
        if step.asked.is_empty() {
            c = c.push(word(arg(step, "question")));
        }
        for (q, a) in &step.asked {
            c = c.push(word(q.as_str())).push(selectable_text(format!("You: {}", if a.is_empty() { "You decide" } else { a })).size(13.0));
        }
    }
    if bad {
        c = c.push(alarm(trouble(step)));
    } else if let Some(t) = came(step) {
        c = c.push(word(t));
    }
    if !step.thinking.trim().is_empty() {
        c = c.push(word(format!("Thought: {}", short(&step.thinking.split_whitespace().collect::<Vec<_>>().join(" "), 260))));
    }
    widget::row::with_capacity(2).spacing(s.space_xs).push(if state == State::Done { art::step(&step.action, 24.0) } else { dot(state, 24) }).push(c).into()
}

/// The arguments of a step that is no form, in the words of the vocabulary.
fn others(s: &Step) -> Vec<(String, String)> {
    if ["page.fill", "ask", "reply"].contains(&s.action.as_str()) {
        return Vec::new();
    }
    let v: serde_json::Value = serde_json::from_str(&s.args).unwrap_or_default();
    let one = |(k, v): (&String, &serde_json::Value)| {
        // A handle says nothing to a person; a button is named in the line above.
        let t = match (k.as_str(), s.names.get(&arg(s, k))) {
            ("element", _) if s.action == "page.click" => return None,
            ("element", Some(name)) => name.clone(),
            _ => v.as_str().map_or_else(|| v.to_string(), str::to_string),
        };
        let t = t.trim();
        let name: String = k.chars().take(1).flat_map(char::to_uppercase).chain(k.chars().skip(1)).collect();
        (!t.is_empty()).then(|| (name.replace('_', " "), if t.starts_with("vault:") { t.to_string() } else { short(t, 160) }))
    };
    v.as_object().into_iter().flatten().filter_map(one).collect()
}

/// What a step that worked came to, when that is not clear from the step itself.
fn came(s: &Step) -> Option<String> {
    if ["", "page.fill", "ask", "reply"].contains(&s.action.as_str()) {
        return None;
    }
    let v = data(s);
    let text = ["changed", "text", "hint"].iter().find_map(|k| v[*k].as_str()).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty());
    match v["data"].as_array().map(Vec::len) {
        Some(0) => Some("Nothing found".into()),
        // Of a page these are its fields and buttons.
        Some(n) if s.action.starts_with("web.open") || s.action.starts_with("tabs.") || s.action.starts_with("page.") => Some(format!("{} on the page", many(n, "element"))),
        Some(n) => Some(format!("{} found", n)),
        None => text.map(|t| short(&t, 200)),
    }
}

/// Why something did not work, set apart from the values around it.
fn alarm<'a>(t: String) -> Element<'a, Message> {
    let s = theme::spacing();
    let style = Container::custom(|t| {
        let c = State::Failed.colors(t.cosmic()).0;
        container::Style { background: Some(Background::Color(Color { a: 0.12, ..c })), border: Border { radius: t.cosmic().radius_s().into(), width: 1.0, color: Color { a: 0.4, ..c } }, ..Default::default() }
    });
    let row = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(icon::from_name("dialog-warning-symbolic").size(14).icon()).push(selectable_text(t).size(13.0).width(Length::Fill));
    container(row).padding([s.space_xxs, s.space_xs]).width(Length::Fill).class(style).into()
}

/// A value that stays in My data: only its name.
pub fn chip<'a>(t: String) -> Element<'a, Message> {
    let s = theme::spacing();
    let style = Container::custom(|t| container::Style { background: Some(Background::Color(Color { a: 0.16, ..Color::from(t.cosmic().accent_color()) })), border: Border { radius: 99.0.into(), ..Default::default() }, ..Default::default() });
    container(text::caption(t)).padding([1, s.space_xs]).class(style).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(call: i64, page: &str, action: &str, args: &str, result: &str, error: &str) -> Step {
        Step { call, page: page.into(), action: action.into(), args: args.into(), result: format!("<result>{result}</result>"), error: error.into(), ..Step::default() }
    }

    #[test]
    fn a_run_is_cut_into_its_pages() {
        let mut steps = vec![
            step(1, "", "vault.get", "{}", "{}", ""),
            step(2, "One", "web.open", "{}", r#"{"data":[{"handle":"e1","label":"City *"},{"handle":"e2","label":"Code *"},{"handle":"e3","label":"Next"}]}"#, ""),
            step(3, "One", "page.fill", r#"{"fields":"e1 = vault:city\ne2 = 12"}"#, r#"{"data":[{"label":"Code *","problem":"too short"}]}"#, "failed"),
            step(4, "One", "page.click", r#"{"element":"e3"}"#, "{}", ""),
            step(5, "Two", "page.click", r#"{"element":"e3"}"#, "{}", "failed"),
        ];
        name_all(&mut steps);
        assert_eq!(about(&steps[1..4]), "1 field filled  ·  pressed \"Next\"");
        assert_eq!((fields(&steps[2])[0].clone(), trouble(&steps[2])), (("City".into(), "vault:city".into()), "Code: too short".into()));
        let mut r = Run { steps, stuck: Some(Stuck { call: 5, ..Stuck::default() }), ..Run::default() };
        let l = |r: &Run, over, waits| parts(r, over, waits).into_iter().map(|p| (p.title, p.state)).collect::<Vec<_>>();
        assert_eq!(l(&r, true, false), [("Get ready".into(), State::Done), ("One".into(), State::Done), ("Two".into(), State::Failed)]);
        r.stuck = None;
        assert_eq!((l(&r, false, false)[2].1, l(&r, false, true)[2].1, l(&r, true, false)[2].1), (State::Running, State::Waits, State::Done));
        // While the model thinks, the run is still on its page.
        r.steps.push(Step { seconds: -1.0, ..Step::default() });
        assert_eq!((l(&r, false, false).len(), did(&r.steps[5]).as_str()), (3, "Think about the next step"));
        r.steps.pop();
        // Without pages, each step stands alone.
        r.steps.iter_mut().for_each(|s| s.page.clear());
        assert_eq!(l(&r, true, false).len(), 5);
    }

    #[test]
    fn each_page_keeps_the_names_of_its_own_fields() {
        let page = |label: &str| format!(r#"{{"data":[{{"handle":"e1","label":"{label}"}},{{"handle":"e2","label":"Next"}}]}}"#);
        let fill = r#"{"fields":"e1 = x"}"#;
        let mut l = vec![
            step(1, "One", "web.open", r#"{"url":"https://a.example/"}"#, &page("City"), ""),
            step(2, "One", "page.fill", fill, "{}", ""),
            // The answer to this click is the next page already.
            step(3, "One", "page.click", r#"{"element":"e2"}"#, &page("Street").replace("Next", "Send"), ""),
            step(4, "Two", "page.fill", fill, "{}", ""),
            step(5, "Two", "page.click", r#"{"element":"e2"}"#, "{}", ""),
            step(6, "Two", "page.type", r#"{"element":"e1","text":"vault:street"}"#, "{}", ""),
        ];
        name_all(&mut l);
        assert_eq!((fields(&l[1])[0].0.as_str(), fields(&l[3])[0].0.as_str()), ("City", "Street"));
        assert_eq!((did(&l[2]), did(&l[4])), ("Press \"Next\"".into(), "Press \"Send\"".into()));
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!((others(&l[0]), others(&l[2]), others(&l[5])), (vec![s("Url", "https://a.example/")], vec![], vec![s("Element", "Street"), s("Text", "vault:street")]));
        assert_eq!((came(&l[0]), came(&l[1])), (Some("2 elements on the page".into()), None));
    }
}
