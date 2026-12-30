//! How a workflow looks as a way with stops (D111): the signs on a line, and a step in plain words. The names of
//! the actions and the handles of a page are for the model; here a person reads.

use cosmic::iced::{Alignment, Background, Border, Color, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Container};
use cosmic::widget::{self, container, text};

use crate::Message;
use crate::pages::action_word;
use crate::process::{chip, faint, word};
use crate::start::words;

/// The signs stand in a line as wide as this.
pub const SIGN: f32 = 36.0;

/// The space on the way above and below a sign.
fn way<'a>(on: bool, height: Length) -> Element<'a, Message> {
    container(widget::space()).width(2.0).height(height).class(Container::custom(move |t| container::Style { background: on.then(|| Background::Color(faint(t.cosmic(), 0.22))), ..Default::default() })).into()
}

/// A stop: its sign on the line, and the card beside it. `above` and `below`: the line goes on there.
pub fn stop<'a>(sign: Element<'a, Message>, above: bool, below: bool, c: Element<'a, Message>) -> Element<'a, Message> {
    let side = widget::column::with_capacity(3).align_x(Alignment::Center).width(SIGN).height(Length::Fill).push(way(above, Length::Fixed(10.0))).push(sign).push(way(below, Length::Fill));
    // As high as the card beside it.
    widget::row::with_capacity(2).spacing(theme::spacing().space_s).push(side).push(container(c).width(Length::Fill)).height(Length::Shrink).into()
}

/// The line between two stops, with what stands on it.
pub fn between<'a>(c: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let (gap, n) = if c.is_some() { (3.0, 3) } else { (12.0, 1) };
    let mut side = widget::column::with_capacity(n).align_x(Alignment::Center).width(SIGN).push(way(true, Length::Fixed(gap)));
    if let Some(c) = c {
        side = side.push(c).push(way(true, Length::Fixed(gap)));
    }
    side.into()
}

/// A piece of a value: words, or something that the run puts in.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Words(String),
    /// It is written like this in the text, and is called like this.
    Put(String),
}

/// What stands for a place `<...>`, in words. `asks` = the names of the questions.
fn place(hole: &str, asks: &[&str]) -> String {
    if let Some((n, what)) = hole.strip_prefix("from step ").and_then(|t| t.split_once(':')) {
        return format!("Step {}: {}", n.trim(), thing(what));
    }
    if asks.contains(&hole) { format!("Your answer: {}", hole.replace('_', " ")) } else { words(hole) }
}

/// "the handle of the button" is the button.
fn thing(t: &str) -> &str {
    let t = t.trim();
    ["the handle of ", "handle of "].iter().find_map(|p| t.strip_prefix(p)).unwrap_or(t)
}

/// Cuts a value into its pieces.
pub fn pieces(t: &str, asks: &[&str]) -> Vec<Piece> {
    let mut l = Vec::new();
    let mut rest = t;
    while let Some((before, hole, after)) = rest.split_once('<').and_then(|(b, r)| r.split_once('>').map(|(h, a)| (b, h, a))) {
        if !before.trim().is_empty() {
            l.push(Piece::Words(before.trim().into()));
        }
        l.push(Piece::Put(place(hole, asks)));
        rest = after;
    }
    if !rest.trim().is_empty() {
        l.push(Piece::Words(rest.trim().into()));
    }
    l
}

/// A text with its places in words, as one line.
pub fn plain(t: &str, asks: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some((before, hole, after)) = rest.split_once('<').and_then(|(b, r)| r.split_once('>').map(|(h, a)| (b, h, a))) {
        out += &format!("{before}\"{}\"", place(hole, asks));
        rest = after;
    }
    out + rest
}

/// The value is one thing that an earlier step found: which step, and what.
fn found(t: &str) -> Option<(&str, &str)> {
    let hole = t.trim().strip_prefix('<')?.strip_suffix('>')?;
    let (n, what) = hole.strip_prefix("from step ")?.split_once(':')?;
    Some((n.trim(), thing(what)))
}

/// A step in words, and the arguments that these words do not say yet, each with its name.
pub fn says(action: &str, args: &[(String, String)]) -> (String, Vec<(String, String)>) {
    let get = |name: &str| args.iter().find(|a| a.0 == name).map(|a| a.1.trim()).filter(|t| !t.is_empty());
    let mut said: Vec<&str> = Vec::new();
    let mut more: Vec<(String, String)> = Vec::new();
    let title = match action {
        "page.click" | "page.type" => {
            let verb = if action == "page.click" { "Press" } else { "Type into" };
            match get("element").and_then(found) {
                Some((n, what)) => {
                    said.push("element");
                    more.push(("Found in".into(), format!("Step {n}")));
                    // A name of a button is written as it is on the page.
                    if what.starts_with(char::is_uppercase) { format!("{verb} \"{what}\"") } else { format!("{verb} {what}") }
                }
                None if action == "page.click" => "Press a button on the page".into(),
                None => "Type into a field of the page".into(),
            }
        }
        "tabs.get" => {
            said.push("what");
            match (get("match"), get("what")) {
                (Some(t), _) if !t.contains('<') => {
                    said.push("match");
                    format!("Look for \"{t}\" on the page")
                }
                (_, Some("text")) => "Read the text of the page".into(),
                (_, Some("elements")) => "Look at the buttons and fields of the page".into(),
                _ => "Read the page".into(),
            }
        }
        "page.fill" => "Fill in the fields of the page".into(),
        "files.create" => "Create a file".into(),
        "files.write" => "Write a file".into(),
        "files.edit" => "Change a file".into(),
        "files.copy" => "Copy a file".into(),
        "files.move" => "Move a file".into(),
        "docs.set" => "Change the look of a document".into(),
        "docs.export" => "Save a document in another format".into(),
        "sheets.set" => "Change a cell of a table".into(),
        a => action_word(a).into(),
    };
    more.extend(args.iter().filter(|(k, v)| !said.contains(&k.as_str()) && !v.trim().is_empty()).map(|(k, v)| (called(k), v.trim().to_string())));
    (title, more)
}

/// The name of an argument for a person.
pub fn called(name: &str) -> String {
    match name {
        "url" => "Address".into(),
        "query" => "Search for".into(),
        "match" => "Look for".into(),
        "element" => "What on the page".into(),
        "what" => "Read what".into(),
        "dest" => "New place".into(),
        a => words(a),
    }
}

/// A value: its places stand out from the words around them. A long one is a text that wraps.
fn value<'a>(t: &str, asks: &[&str], narrow: bool) -> Element<'a, Message> {
    let long = if narrow { 26 } else { 62 };
    let l = pieces(t, asks);
    let size: usize = l.iter().map(|p| match p { Piece::Words(t) | Piece::Put(t) => t.chars().count() + 3 }).sum();
    if size > long || !l.iter().any(|p| matches!(p, Piece::Put(_))) {
        return text::body(crate::short(&plain(t, asks).split_whitespace().collect::<Vec<_>>().join(" "), 200)).width(Length::Fill).into();
    }
    let one = |p| match p {
        Piece::Words(t) => text::body(t).into(),
        Piece::Put(t) => chip(t),
    };
    widget::row::with_children(l.into_iter().map(one).collect::<Vec<_>>()).spacing(theme::spacing().space_xxs).align_y(Alignment::Center).into()
}

/// Names and values, one below the other.
pub fn values<'a>(l: &[(String, String)], asks: &[&str], narrow: bool) -> Element<'a, Message> {
    let s = theme::spacing();
    let line = |(name, t): &(String, String)| {
        let t: Element<'a, Message> = if name == "Found in" { chip(t.clone()) } else { value(t, asks, narrow) };
        Element::from(widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(container(word(name.clone())).width(if narrow { 72.0 } else { 104.0 })).push(t))
    };
    widget::column::with_children(l.iter().map(line).collect::<Vec<_>>()).spacing(s.space_xxs).into()
}

/// The head of a page: its sign, what it is, and a line about it.
pub fn top<'a>(sign: Element<'a, Message>, title: impl Into<std::borrow::Cow<'a, str>> + 'a, about: impl Into<std::borrow::Cow<'a, str>> + 'a, end: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let s = theme::spacing();
    let words = widget::column::with_capacity(2).spacing(s.space_xxxs).width(Length::Fill).push(text::title3(title)).push(word(about));
    container(widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(sign).push(words).push_maybe(end)).padding([0, 0, s.space_xxs, 0]).into()
}

/// Nothing is here yet: what will be, and how it comes here.
pub fn empty<'a>(sign: &str, title: &'a str, about: &'a str, end: Option<Element<'a, Message>>) -> Element<'a, Message> {
    let s = theme::spacing();
    let words = widget::column::with_capacity(4).spacing(s.space_xs).align_x(Alignment::Center).max_width(440.0).push(crate::art::tile(sign, 64.0)).push(text::title4(title)).push(text::body(about).align_x(Alignment::Center)).push_maybe(end);
    crate::process::card(container(words).padding(s.space_l).center_x(Length::Fill), None)
}

/// One tab of a row: its name, a mark when something needs a look, and whether it is shown.
pub fn tab<'a>(name: &'a str, mark: Option<(&'static str, &'static str)>, on: bool, to: Message) -> Element<'a, Message> {
    let s = theme::spacing();
    let line = container(widget::space()).width(Length::Fill).height(3.0).class(Container::custom(move |t| container::Style { background: on.then(|| Background::Color(t.cosmic().accent_color().into())), border: Border { radius: 2.0.into(), ..Default::default() }, ..Default::default() }));
    let head = widget::row::with_capacity(2).spacing(s.space_xxs).align_y(Alignment::Center).push(if on { text::heading(name) } else { text::body(name) }).push_maybe(mark.map(|m| widget::icon::from_name(m.0).size(14).icon()));
    // As wide as its name in the bold letters of the shown tab.
    let wide = name.chars().count() as f32 * 8.4 + if mark.is_some() { 20.0 } else { 0.0 } + 20.0;
    let c = widget::column::with_capacity(2).spacing(s.space_xxs).align_x(Alignment::Center).width(wide).push(head).push(line);
    let label = format!("{name}{}{}", mark.map_or(String::new(), |m| format!(", {}", m.1)), if on { ", shown" } else { "" });
    widget::button::custom(c).name(label).class(theme::Button::ListItem(theme::active().cosmic().radius_s())).padding([s.space_xxs, 0, 0, 0]).on_press(to).into()
}

/// A quiet ground for what stands apart in a card.
pub fn ground<'a>() -> Container<'a> {
    Container::custom(|t| {
        let c = t.cosmic();
        container::Style { background: Some(Background::Color(faint(c, 0.045))), border: Border { radius: c.radius_s().into(), width: 0.0, color: Color::TRANSPARENT }, ..Default::default() }
    })
}

/// A step went to another place: what points to a step points to it still, as "<from step 2: ...>" or "skip steps 4
/// and 5". `to` = its new number; nothing = it is gone, and a ? stands there.
pub fn moved(t: &str, to: impl Fn(usize) -> Option<usize>) -> String {
    let mut out = String::new();
    // The words before this one lead to the number of a step.
    let mut here = false;
    for w in t.split_inclusive(char::is_whitespace) {
        let digits = w.len() - w.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        match w[..digits].parse::<usize>() {
            Ok(n) if here && !w[digits..].starts_with(char::is_alphanumeric) => {
                out += &to(n).map_or("?".into(), |n| n.to_string());
                out += &w[digits..];
                // "step 2. 3 of them" is over at the point.
                here = matches!(w[digits..].trim_end(), "" | ",");
            }
            _ => {
                let word = w.trim().to_lowercase();
                here = matches!(word.as_str(), "step" | "steps") || here && matches!(word.as_str(), "and" | "or" | "to");
                out += w;
            }
        }
    }
    out
}

/// It points to a step that is gone.
pub fn lost(t: &str) -> bool {
    let l: Vec<String> = t.split_whitespace().map(str::to_lowercase).collect();
    l.windows(2).any(|w| w[1].starts_with('?') && ["step", "steps", "and", "or", "to"].contains(&w[0].as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(a: &[(&str, &str)]) -> Vec<(String, String)> {
        a.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_step_is_said_in_plain_words() {
        let one = |a: &str, args: &[(&str, &str)]| says(a, &l(args));
        assert_eq!(one("page.click", &[("element", "<from step 2: the handle of the button that applies>")]), ("Press the button that applies".into(), l(&[("Found in", "Step 2")])));
        assert_eq!(one("page.click", &[("element", "<from step 4: the handle of Continue>")]).0, "Press \"Continue\"");
        assert_eq!(one("page.click", &[("element", "e5")]), ("Press a button on the page".into(), l(&[("What on the page", "e5")])));
        assert_eq!(one("tabs.get", &[("tab", "<from step 1: the handle of the tab>"), ("what", "elements"), ("match", "Apply")]), ("Look for \"Apply\" on the page".into(), l(&[("Tab", "<from step 1: the handle of the tab>")])));
        assert_eq!(one("web.open", &[("url", "<job_url>"), ("query", " ")]), ("Open a web page".into(), l(&[("Address", "<job_url>")])));
        assert_eq!(pieces("Mail to <who> now, <from step 1: the handle of the tab>", &["who"]), [Piece::Words("Mail to".into()), Piece::Put("Your answer: who".into()), Piece::Words("now,".into()), Piece::Put("Step 1: the tab".into())]);
        assert_eq!((plain("a < b", &[]), plain("Follow <job_url>.", &[])), ("a < b".into(), "Follow \"Job url\".".into()));
    }

    #[test]
    fn numbers_follow_a_step_that_moves() {
        let t = "<from step 1: a> and <from step 3: b> <x> <from step ?: c>";
        assert_eq!(moved(t, |n| Some(if n >= 2 { n + 1 } else { n })), "<from step 1: a> and <from step 4: b> <x> <from step ?: c>");
        assert_eq!(moved(t, |n| (n != 3).then_some(n)), "<from step 1: a> and <from step ?: b> <x> <from step ?: c>");
        let t = "Skip steps 4 and 5, take step 3. 5 times is too much; step 2nd";
        assert_eq!(moved(t, |n| Some(n + 1)), "Skip steps 5 and 6, take step 4. 5 times is too much; step 2nd");
        assert!(lost(&moved("skip steps 4 and 5", |n| (n != 5).then_some(n))) && lost("<from step ?: a>") && !lost("Is it open ? Go to step 3"));
    }
}
