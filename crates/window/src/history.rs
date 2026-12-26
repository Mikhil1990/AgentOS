//! The runs of one workflow (part 2 of docs/ui-plan.md): how often it finished, how long it takes, where it
//! stops, and the same for each version, so that a change of it can be judged.

use std::collections::HashMap;

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Button, Container};
use cosmic::widget::{self, button, container, icon, text};
use serde::Deserialize;

use crate::process::{State, Stuck, badge, card, many, tile, word};
use crate::{App, Message, Page, time};

/// Bars of the chart, and in a narrow window.
const BARS: usize = 20;
const FEW_BARS: usize = 8;
const HIGH: f64 = 96.0;
/// The widest that a bar becomes.
const WIDE: f32 = 64.0;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Brief {
    pub request: i64,
    pub text: String,
    pub kind: String,
    pub version: i64,
    pub claude: bool,
    pub start: i64,
    pub end: i64,
    pub seconds: f64,
    pub waited: f64,
    pub questions: i64,
    pub stuck: Option<Stuck>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Version {
    pub n: i64,
    pub t: i64,
    pub by: String,
    pub what: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct History {
    pub runs: Vec<Brief>,
    pub versions: Vec<Version>,
}

impl Brief {
    fn state(&self) -> State {
        match () {
            _ if self.end == 0 => State::Running,
            _ if self.stuck.is_some() => State::Failed,
            _ => State::Done,
        }
    }
    /// How long it worked; the time that it waited for the user says nothing about the workflow.
    fn worked(&self) -> f64 {
        (self.seconds - self.waited).max(0.0)
    }
}

/// Runs that are over, how many of them finished, and the time in the middle of those.
#[derive(Debug, PartialEq)]
struct Sum {
    runs: usize,
    finished: usize,
    usual: Option<f64>,
}

fn sum<'a>(l: impl Iterator<Item = &'a Brief>) -> Sum {
    let (mut runs, mut times) = (0, Vec::new());
    for r in l.filter(|r| r.end > 0) {
        runs += 1;
        if r.stuck.is_none() {
            times.push(r.worked());
        }
    }
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let usual = (n > 0).then(|| if n % 2 == 1 { times[n / 2] } else { f64::midpoint(times[n / 2 - 1], times[n / 2]) });
    Sum { runs, finished: n, usual }
}

impl Sum {
    fn share(&self) -> String {
        if self.runs == 0 { "–".into() } else { format!("{} %", (100 * self.finished + self.runs / 2) / self.runs) }
    }
    fn time(&self) -> String {
        self.usual.map_or("–".into(), time::span)
    }
}

/// The page where most of the runs that stopped did so: its name, and how many.
fn stops(l: &[Brief]) -> Option<(&str, usize)> {
    let mut n: HashMap<&str, usize> = HashMap::new();
    for s in l.iter().filter_map(|r| r.stuck.as_ref()).filter(|s| !s.page.is_empty()) {
        *n.entry(&s.page).or_default() += 1;
    }
    n.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
}

fn open(r: &Brief) -> Message {
    Message::OpenRun(r.request, r.text.clone(), r.kind.clone(), r.claude)
}

fn result(r: &Brief) -> &'static str {
    match r.state() {
        State::Running => "Running",
        State::Failed => "Stopped",
        _ => "Finished",
    }
}

impl App {
    pub fn view_runs(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let back = button::text("Workflows").leading_icon(icon::from_name("go-previous-symbolic").size(16)).on_press(Message::Go(Page::Workflows));
        let c = widget::column::with_capacity(8).spacing(s.space_s).push(back).push(text::title4(format!("Runs of \"{}\"", self.runs_of.1)));
        let Some(h) = &self.runs else {
            return c.push(text::body(if self.runs_problem.is_empty() { "Reading the runs".into() } else { format!("The runs cannot be read: {}", self.runs_problem) })).into();
        };
        if h.runs.is_empty() {
            let words = widget::column::with_capacity(3).spacing(s.space_xs).align_x(Alignment::Center).push(icon::from_name("document-open-recent-symbolic").size(48).icon()).push(text::heading("No runs yet")).push(word("Ask for something that this workflow is for. Each run then stands here with its steps."));
            return c.push(card(container(words).padding(s.space_l).center_x(Length::Fill), None)).into();
        }
        let all = sum(h.runs.iter());
        let mut tiles = vec![tile(all.runs.to_string(), if all.runs == 1 { "run" } else { "runs" }), tile(all.share(), "finished"), tile(all.time(), "usual time")];
        if let Some((page, n)) = stops(&h.runs) {
            tiles.push(tile(page.to_string(), if n == 1 { "stopped here once" } else { "usually stops here" }));
        }
        let tiles = widget::flex_row(tiles).row_spacing(s.space_xs).column_spacing(s.space_l);
        let top = widget::column::with_capacity(4).spacing(s.space_s).push(tiles).push(widget::divider::horizontal::default()).push(self.view_chart(&h.runs)).push(word("Times are without the time that a run waited for you."));
        let mut c = c.push(card(container(top).padding(s.space_s), None));
        if !h.versions.is_empty() {
            c = c.push(text::heading("Versions")).push(self.view_versions(h));
        }
        c = c.push(text::heading("All runs"));
        let mut l = widget::column::with_capacity(h.runs.len() * 2);
        for (i, r) in h.runs.iter().enumerate() {
            if i > 0 {
                l = l.push(widget::divider::horizontal::light());
            }
            l = l.push(self.view_run_line(r));
        }
        c.push(card(l, None)).into()
    }

    /// One bar for each run, the oldest first. A click opens it.
    fn view_chart<'a>(&self, runs: &'a [Brief]) -> Element<'a, Message> {
        let s = theme::spacing();
        let shown: Vec<&Brief> = runs.iter().filter(|r| r.end > 0).take(if self.core.is_condensed() { FEW_BARS } else { BARS }).collect();
        let most = shown.iter().map(|r| r.worked()).fold(1.0, f64::max);
        let mut row = widget::row::with_capacity(shown.len()).spacing(s.space_xxs).align_y(Alignment::End);
        let (mut under, mut before) = (widget::row::with_capacity(shown.len()).spacing(s.space_xxs), 0);
        for r in shown.iter().rev() {
            let state = r.state();
            let high = (HIGH * r.worked() / most).max(4.0) as f32;
            // One that stopped is an outline with a mark on it, so that the colour is not the only sign.
            let bar = container(widget::space()).width(Length::Fill).height(high).class(Container::custom(move |t| {
                let c = state.colors(t.cosmic()).0;
                let hollow = state == State::Failed;
                container::Style {
                    background: Some(Background::Color(if hollow { Color { a: 0.2, ..c } } else { c })),
                    border: Border { radius: [4.0, 4.0, 0.0, 0.0].into(), width: if hollow { 1.5 } else { 0.0 }, color: c },
                    ..Default::default()
                }
            }));
            let mark = (state == State::Failed).then(|| icon::from_name("dialog-warning-symbolic").size(14).icon());
            let col = widget::column::with_capacity(2).spacing(2).width(Length::Fill).align_x(Alignment::Center).push_maybe(mark).push(bar);
            let mut about = format!("{}, {}. Version {}, {}", result(r), time::span(r.worked()), r.version, time::ago(r.start));
            if let Some(x) = r.stuck.as_ref().filter(|x| !x.page.is_empty()) {
                about += &format!(". At \"{}\"", x.page);
            }
            let b = button::custom(col).name(about.clone()).class(Button::ListItem([4.0, 4.0, 0.0, 0.0])).padding(0).width(Length::Fill).on_press(open(r));
            row = row.push(container(widget::tooltip(b, text::caption(about), widget::tooltip::Position::Top)).width(Length::Fill).max_width(WIDE));
            // Under the first bar of each version, so that one sees what a change of the workflow did.
            let name = if r.version > 0 && r.version != before { format!("v{}", r.version) } else { String::new() };
            before = r.version;
            under = under.push(container(word(name)).width(Length::Fill).max_width(WIDE));
        }
        let key = |state, name| badge(state, name);
        let head = widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center).push(container(text::heading("Time of the last runs")).width(Length::Fill)).push(key(State::Done, "Finished")).push_maybe(shown.iter().any(|r| r.stuck.is_some()).then(|| key(State::Failed, "Stopped")));
        // The upper line is the longest time; the bars stand on the lower one. A mark has its place above the bar.
        let top = widget::column::with_capacity(2).push(word(time::span(most))).push(widget::divider::horizontal::light());
        let row = container(row).height(HIGH as f32 + 18.0).align_y(Alignment::End);
        let plot = widget::column::with_capacity(4).push(top).push(row).push(widget::divider::horizontal::default()).push(under);
        widget::column::with_capacity(3).spacing(s.space_xxs).push(head).push(plot).push(word("Oldest first. The upper line is the longest time; v1, v2 and so on is where a new version began.")).into()
    }

    fn view_versions<'a>(&self, h: &'a History) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut l = widget::column::with_capacity(h.versions.len() * 2);
        for (i, v) in h.versions.iter().enumerate() {
            let x = sum(h.runs.iter().filter(|r| r.version == v.n));
            let by = match v.by.as_str() {
                "claude" => "by Claude",
                "owner" => "by you",
                _ => "by the app",
            };
            let words = widget::column::with_capacity(2).spacing(2).width(Length::Fill).push(text::body(format!("Version {}", v.n))).push(word(format!("{}  ·  {by}  ·  {}", v.what, time::ago(v.t))));
            let numbers = if x.runs == 0 { "No runs yet".into() } else { format!("{} of {} finished  ·  {}", x.finished, many(x.runs, "run"), x.time()) };
            if i > 0 {
                l = l.push(widget::divider::horizontal::light());
            }
            l = l.push(container(self.beside(words, text::body(numbers))).padding([s.space_xs, s.space_s]));
        }
        card(l, None)
    }

    fn view_run_line<'a>(&self, r: &'a Brief) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut l = vec![time::ago(r.start)];
        if r.version > 0 {
            l.push(format!("Version {}", r.version));
        }
        l.push(if r.claude { "With Claude" } else { "On this computer" }.into());
        l.push(many(r.questions.max(0) as usize, "question"));
        let mut words = widget::column::with_capacity(3).spacing(2).width(Length::Fill).push(text::body(&r.text)).push(word(l.join("  ·  ")));
        if let Some(x) = &r.stuck {
            words = words.push(word(if x.page.is_empty() { format!("Why: {}", x.why) } else { format!("At \"{}\": {}", x.page, x.why) }));
        }
        let end = widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(word(time::span(r.worked()))).push(badge(r.state(), result(r))).push(icon::from_name("go-next-symbolic").size(16).icon());
        button::custom(self.beside(words, end)).name(format!("{}. {}. Show the steps", r.text, result(r))).class(Button::ListItem(theme::active().cosmic().radius_s())).padding([s.space_xs, s.space_s]).width(Length::Fill).on_press(open(r)).into()
    }

    /// Two things in a line; in a narrow window one below the other.
    fn beside<'a>(&self, a: impl Into<Element<'a, Message>>, b: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        let s = theme::spacing();
        if self.core.is_condensed() {
            widget::column::with_capacity(2).spacing(s.space_xxs).push(a).push(b).into()
        } else {
            widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(a).push(b).into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_a_workflow() {
        let run = |seconds: f64, page: Option<&str>, end| Brief { seconds, waited: 10.0, end, stuck: page.map(|p| Stuck { page: p.into(), ..Stuck::default() }), ..Brief::default() };
        let l = [run(50.0, None, 1), run(30.0, None, 1), run(99.0, Some("Two"), 1), run(5.0, Some("One"), 1), run(5.0, Some("Two"), 1), run(1.0, None, 0)];
        let x = sum(l.iter());
        // The one that runs still counts nowhere; the usual time is of those that finished.
        assert_eq!((x.runs, x.finished, x.usual, x.share().as_str()), (5, 2, Some(30.0), "40 %"));
        assert_eq!(stops(&l), Some(("Two", 2)));
        let none = sum([].iter());
        assert_eq!((none.share().as_str(), none.time().as_str(), stops(&[])), ("–", "–", None));
    }
}
