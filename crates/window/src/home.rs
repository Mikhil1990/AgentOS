//! The first screen (D110): the request box in a sky that follows the hour, what goes on now, the workflows to run
//! again, and an example for each area that is switched on.

use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit};
use cosmic::iced::{Alignment, Background, Border, Color, Degrees, Length, Shadow, Vector, gradient};
use cosmic::prelude::*;
use cosmic::theme::{self, Button, Container};
use cosmic::widget::{self, button, container, icon, text, text_input};

use crate::art::{self, Day, Mood};
use crate::flows::Flow;
use crate::pages::EXAMPLES;
use crate::process::{State, badge, faint, word};
use crate::{App, Message, Page, TO_CLAUDE, claude_button, short, start, time};

/// Cards beside each other.
const COLUMNS: usize = 3;
/// Workflows that can be run from here.
const FLOWS: usize = 3;

fn white(a: f32) -> Color {
    Color { a, ..Color::WHITE }
}

/// A card that can be pressed as a whole.
pub fn press<'a>(c: impl Into<Element<'a, Message>>, name: String, high: Length, to: Message) -> Element<'a, Message> {
    let s = theme::spacing();
    let look = |over: f32, frame: f32| {
        move |focus: bool, t: &cosmic::Theme| {
            let c = t.cosmic();
            let on = Color::from(c.on_primary_component_color());
            let accent = Color::from(c.accent_color());
            widget::button::Style {
                background: Some(Background::Color(if c.is_dark { c.primary_component_color() } else { c.primary_container_color() }.into())),
                overlay: (over > 0.0).then_some(Background::Color(Color { a: over, ..accent })),
                border_radius: c.corner_radii.radius_m.into(),
                border_width: if focus { 2.0 } else { 1.0 },
                border_color: if focus { accent } else if frame > 0.0 { Color { a: frame, ..accent } } else { faint(c, 0.1) },
                icon_color: Some(on),
                text_color: Some(on),
                ..widget::button::Style::new()
            }
        }
    };
    let (rest, over, down) = (look(0.0, 0.0), look(0.05, 0.6), look(0.12, 0.8));
    let off = look(0.0, 0.0);
    let class = Button::Custom { active: Box::new(rest), disabled: Box::new(move |t| off(false, t)), hovered: Box::new(over), pressed: Box::new(down) };
    button::custom(c).name(name).class(class).padding(s.space_s).width(Length::Fill).height(high).on_press(to).into()
}

fn lines<'a>(t: &'a str, n: usize) -> widget::Text<'a, cosmic::Theme> {
    text::body(t).ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(n)))
}

/// The cards in rows; one below the other in a narrow window.
pub fn grid(cards: Vec<Element<'_, Message>>, columns: usize) -> Element<'_, Message> {
    let s = theme::spacing();
    let mut c = widget::column::with_capacity(cards.len().div_ceil(columns)).spacing(s.space_s);
    let mut cards = cards.into_iter().peekable();
    while cards.peek().is_some() {
        let mut row = widget::row::with_capacity(columns).spacing(s.space_s).height(Length::Shrink);
        for _ in 0..columns {
            row = row.push(cards.next().unwrap_or_else(|| widget::space().width(Length::Fill).into()));
        }
        c = c.push(row);
    }
    c.into()
}

impl App {
    fn mood(&self) -> Mood {
        match self.state.as_str() {
            "none" | "failed" => Mood::Unwell,
            _ if self.unfinished() => Mood::Busy,
            "" | "off" => Mood::Asleep,
            "loading" | "waiting" => Mood::Waking,
            _ => Mood::Awake,
        }
    }

    pub fn view_new(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let narrow = self.core.is_condensed();
        let columns = if narrow { 1 } else { COLUMNS };
        let mut c = widget::column::with_capacity(8).spacing(s.space_m).push(self.view_sky());
        let live: Vec<_> = self.entries.iter().enumerate().filter(|(_, e)| e.end.is_none()).map(|(i, e)| {
            let (state, name) = if self.needs_user(e) { (State::Waits, "Waits for you") } else if e.before.is_some() { (State::NotYet, "In the queue") } else { (State::Running, "Running") };
            let row = widget::row::with_capacity(3).spacing(s.space_s).align_y(Alignment::Center).push(lines(&e.request, 1).width(Length::Fill)).push(badge(state, name)).push(icon::from_name("go-next-symbolic").size(16).icon());
            press(row, format!("{}. {name}. Show it", e.request), Length::Shrink, Message::Show(i))
        }).collect();
        if !live.is_empty() {
            c = c.push(section("Right now", None, grid(live, 1)));
        }
        // The list has the last used one first.
        let flows: Vec<_> = self.workflows.iter().filter(|f| f.trouble.is_empty() && f.state != "paused").take(FLOWS).map(|f| view_again(f, narrow)).collect();
        if !flows.is_empty() {
            let all = button::text("All workflows").trailing_icon(icon::from_name("go-next-symbolic").size(16)).on_press(Message::Go(Page::Workflows));
            c = c.push(section("Run it again", Some(all.into()), grid(flows, columns)));
        }
        let examples: Vec<_> = EXAMPLES.iter().filter(|e| self.areas.iter().any(|a| a == e.0)).map(|(area, name, example)| {
            let words = widget::column::with_capacity(2).spacing(s.space_xxxs).width(Length::Fill).push(text::heading(*name)).push(word(*example));
            let card: Element<'_, Message> = if narrow { widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(art::tile(area, 36.0)).push(words).into() } else { widget::column::with_capacity(2).spacing(s.space_xs).push(art::tile(area, 36.0)).push(words).into() };
            press(card, format!("{name}: {example}"), if narrow { Length::Shrink } else { Length::Fixed(146.0) }, Message::Example(example))
        }).collect();
        if !examples.is_empty() {
            c = c.push(section("Try one of these", None, grid(examples, columns)));
        }
        c.push(self.view_promise()).into()
    }

    /// The greeting and the request box in the sky.
    fn view_sky(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let narrow = self.core.is_condensed();
        let (hour, date) = time::today();
        let (day, mood) = (Day::at(hour), self.mood());
        let light = |a: f32| Container::custom(move |_| container::Style { text_color: Some(white(a)), icon_color: Some(white(a)), ..Default::default() });
        let n = self.entries.iter().filter(|e| e.end.is_none()).count();
        let how = match mood {
            Mood::Waking if self.state == "waiting" => "The model has to wait",
            Mood::Unwell => "The model is not ready",
            Mood::Busy if n == 1 => "I work on a request",
            Mood::Busy => "I work on your requests",
            Mood::Asleep if self.state.is_empty() => "Connecting",
            Mood::Asleep => "Asleep until you ask, so it takes no memory",
            Mood::Waking => "Waking up. You can already ask",
            Mood::Awake => "Awake, on this computer",
        };
        // Words on the sky do not go over the picture.
        let wide = if narrow { Length::Fill } else { Length::Fixed(330.0) };
        let top = widget::column::with_capacity(3)
            .spacing(s.space_xxs)
            .width(wide)
            .push(container(text::body(format!("{}  ·  {date}", day.greeting()))).class(light(0.86)))
            .push(container(text("What should I do?").size(if narrow { 28.0 } else { 34.0 }).font(cosmic::font::bold())).class(light(1.0)))
            .push(container(text::body(how)).class(light(0.86)));
        let inside = widget::column::with_capacity(2).push(container(top).height(if narrow { 128.0 } else { 172.0 })).push(self.view_ask()).width(Length::Fill);
        let sky = Container::custom(move |_| {
            let c = day.sky();
            let g = gradient::Linear::new(Degrees(104.0)).add_stop(0.0, c[0]).add_stop(0.42, c[1]).add_stop(0.76, c[2]).add_stop(1.0, c[3]);
            container::Style { background: Some(Background::Gradient(g.into())), border: Border { radius: 22.0.into(), ..Default::default() }, ..Default::default() }
        });
        let picture = container(art::scene(&self.areas, mood, day, narrow)).width(Length::Fill).align_x(Alignment::End);
        let back = container(picture).width(Length::Fill).height(Length::Fill).class(sky);
        // The part with the fields gives the size, the picture lies under it.
        cosmic::iced::widget::Stack::new().push(container(inside).padding([s.space_l, s.space_m, s.space_m, s.space_m]).width(Length::Fill)).push_under(back).width(Length::Fill).into()
    }

    /// The request box of the first screen. The field stays the first one in it: else it would lose the focus.
    fn view_ask(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let can = !self.input.trim().is_empty() && self.agent.is_some();
        let input = text_input("Type a request", &self.input).id(self.input_id.clone()).on_input(Message::Input).on_submit(|_| Message::Send).size(16.0).padding([10, 14]).width(Length::Fill);
        let ask = button::suggested("Ask").on_press_maybe(can.then_some(Message::Send));
        let claude = self.claude.then(|| {
            let b = button::standard("Ask Claude").on_press_maybe(can.then_some(Message::AskClaude));
            if can { claude_button(b) } else { b.into() }
        });
        let row = || widget::row::with_capacity(3).spacing(s.space_xs).align_y(Alignment::Center);
        let c = widget::column::with_capacity(4).spacing(s.space_xs);
        let c = if self.core.is_condensed() { c.push(row().push(input)).push(row().push(ask).push_maybe(claude)) } else { c.push(row().push(input).push(ask).push_maybe(claude)) };
        // Only what needs a button or a reason; the rest is said in the sky.
        let trouble = ["none", "failed", "waiting"].contains(&self.state.as_str());
        let paper = Container::custom(|t| {
            let c = t.cosmic();
            let back = if c.is_dark { c.primary_component_color() } else { c.primary_container_color() };
            let shadow = Shadow { color: Color { a: 0.28, ..Color::BLACK }, offset: Vector::new(0.0, 6.0), blur_radius: 20.0 };
            container::Style { text_color: Some(c.on_primary_component_color().into()), icon_color: Some(c.on_primary_component_color().into()), background: Some(Background::Color(back.into())), border: Border { radius: 16.0.into(), ..Default::default() }, shadow, ..Default::default() }
        });
        let c = c.push_maybe((self.references.0.len() > 1).then(|| self.view_reference()));
        container(c.push_maybe(self.view_state().filter(|_| trouble))).padding(s.space_xs).width(Length::Fill).class(paper).into()
    }

    /// What I ask before, and what goes to Anthropic.
    fn view_promise(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let folders = match self.folders.1.as_slice() {
            [] => "I ask you before every change, and before I use a new folder.".to_string(),
            f => format!("I ask you before every change, and before I use a new folder. I can change files in {}.", f.join(", ")),
        };
        let words = widget::column::with_capacity(2).spacing(s.space_xxs).width(Length::Fill).push(word(folders)).push_maybe(self.claude.then(|| word(format!("\"Ask Claude\" is for tasks that I cannot do yet. Claude does it once, and then I can repeat it. {TO_CLAUDE}"))));
        container(widget::row::with_capacity(2).spacing(s.space_xs).push(icon::from_name("channel-secure-symbolic").size(16).icon()).push(words)).padding([0, s.space_xxs]).into()
    }
}

fn section<'a>(title: &'a str, end: Option<Element<'a, Message>>, c: Element<'a, Message>) -> Element<'a, Message> {
    let head = widget::row::with_capacity(2).align_y(Alignment::Center).push(text::title4(title).width(Length::Fill)).push_maybe(end);
    widget::column::with_capacity(2).spacing(theme::spacing().space_xs).push(head).push(c).into()
}

/// A workflow that a click starts again.
fn view_again(f: &Flow, narrow: bool) -> Element<'_, Message> {
    let s = theme::spacing();
    let go = widget::row::with_capacity(2).spacing(s.space_xxs).align_y(Alignment::Center).push(icon::from_name("media-playback-start-symbolic").size(14).icon()).push(text::caption_heading("Run"));
    let when = if f.last == 0 { "Not used yet".into() } else { time::ago(f.last) };
    let title = text::heading(short(&f.title, 44));
    let row = || widget::row::with_capacity(4).spacing(s.space_s).align_y(Alignment::Center);
    let words = widget::column::with_capacity(2).spacing(s.space_xxxs).width(Length::Fill).push(title).push(word(when));
    let card: Element<'_, Message> = if narrow {
        row().push(art::tile(f.sign(), 36.0)).push(words).push_maybe(f.share(40.0)).push(go).into()
    } else {
        let head = row().push(art::tile(f.sign(), 36.0)).push(widget::space().width(Length::Fill)).push_maybe(f.share(44.0));
        widget::column::with_capacity(4).spacing(s.space_xs).push(head).push(container(words).height(Length::Fill)).push(go).into()
    };
    press(card, format!("Run {}", f.title), if narrow { Length::Shrink } else { Length::Fixed(172.0) }, Message::Start(start::Say::Open(f.name.clone())))
}
