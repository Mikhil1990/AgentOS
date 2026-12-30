//! The sidebar: what needs the user, what runs, past requests, and the pages. libcosmic gives its
//! place, the menu button and the folding in a narrow window; its own list has no headings.

use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Button, Container};
use cosmic::widget::{self, button, icon, text};

use crate::{App, Message, Page, short, time};

/// Longer requests are cut before the text is laid out; the rest is cut to the width.
const LINE: usize = 100;

fn item<'a>(sign: Option<&'static str>, label: String, mark: Option<&'static str>, here: bool, to: Message) -> Element<'a, Message> {
    let s = theme::spacing();
    let row = widget::row::with_capacity(3)
        .spacing(s.space_xs)
        .align_y(Alignment::Center)
        .push_maybe(sign.map(|m| icon::from_name(m).size(16).icon()))
        .push(text::body(short(&label, LINE)).ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))).width(Length::Fill))
        .push_maybe(mark.map(|m| icon::from_name(m).size(16).icon()));
    button::custom(row).name(label).selected(here).class(Button::ListItem(theme::active().cosmic().radius_s())).padding([s.space_xxs, s.space_xs]).width(Length::Fill).on_press(to).into()
}

fn head<'a>(t: impl Into<String>) -> Element<'a, Message> {
    let s = theme::spacing();
    widget::container(text::caption_heading(t.into())).padding([s.space_xs, s.space_xs, s.space_xxxs, s.space_xs]).into()
}

impl App {
    pub fn view_sidebar(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut list = widget::column::with_capacity(self.past.len() + 12).spacing(s.space_xxxs).width(Length::Fill);
        let open = |i: usize| self.page == Page::Request(i);
        let live = |needs: bool| self.entries.iter().enumerate().filter(move |(_, e)| e.end.is_none() && self.needs_user(e) == needs);
        for (needs, title, mark) in [(true, "Needs you", Some("dialog-question-symbolic")), (false, "Running", None)] {
            let n = live(needs).count();
            if n > 0 {
                list = list.push(head(if needs { format!("{title} ({n})") } else { title.to_string() }));
            }
            for (i, e) in live(needs) {
                list = list.push(item(None, e.title().to_string(), mark, open(i), Message::Show(i)));
            }
        }
        let (mut day, here) = (String::new(), if let Page::Request(i) = self.page { self.entries[i].id } else { None });
        // A thread that goes on stands above already.
        let going: Vec<i64> = self.entries.iter().filter(|e| e.end.is_none()).flat_map(|e| e.earlier.iter().filter_map(|t| t.id)).collect();
        for (id, t, request, kind, _) in self.past.iter().filter(|p| !going.contains(&p.0)) {
            let d = time::day(*t);
            if d != day {
                list = list.push(head(d.clone()));
                day = d;
            }
            let bad = ["error", crate::LOST].contains(&kind.as_str()).then_some("dialog-warning-symbolic");
            list = list.push(item(None, request.clone(), bad, here == Some(*id), Message::Open(*id)));
        }
        if self.older {
            list = list.push(button::text("Show older").on_press(Message::Older));
        }
        let new = button::standard("New request").leading_icon(icon::from_name("list-add-symbolic").size(16)).width(Length::Fill).on_press(Message::New);
        let pages = [("view-list-symbolic", "Workflows", Page::Workflows), ("document-open-recent-symbolic", "Changes", Page::Changes), ("channel-secure-symbolic", "My data", Page::Data), ("preferences-system-symbolic", "Settings", Page::Settings)].into_iter();
        let pages = pages.fold(widget::column::with_capacity(4).spacing(s.space_xxxs), |c, (sign, name, p)| c.push(item(Some(sign), name.into(), None, self.page == p || p == Page::Workflows && [Page::Runs, Page::Edit, Page::Start].contains(&self.page), Message::Go(p))));
        let all = widget::column::with_capacity(4)
            .spacing(s.space_xs)
            .push(new)
            .push(widget::scrollable(widget::container(list).padding([0, s.space_xs, 0, 0])).height(Length::Fill))
            .push(widget::divider::horizontal::default())
            .push(pages);
        // As wide as libcosmic lets it be: 280, or the whole window when it is narrow.
        widget::container(all).padding(s.space_xs).width(Length::Fixed(10_000.0)).height(Length::Fill).class(Container::custom(widget::nav_bar::nav_bar_style)).into()
    }
}
