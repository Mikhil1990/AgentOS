//! The pages beside a request: changes and settings.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, selectable_text, text, text_input};

use crate::edit::{labelled, part};
use crate::home::{grid, press};
use crate::process::{State, badge, card, word};
use crate::{App, Message, art, flow, service, time};

/// One example for each area: what it is called, and a request.
pub const EXAMPLES: [(&str, &str, &str); 6] = [
    ("files", "Files", "Find the newest PDF in my Downloads"),
    ("documents", "Documents", "Find the newest document in Documents and sum it up in three lines"),
    ("web", "Web", "How high is the Matterhorn? Look it up on the web"),
    ("email", "Email", "Which unread mails came today?"),
    ("calendar", "Calendar", "What is in my calendar tomorrow?"),
    ("claude_logs", "Sessions with Claude", "What did I do with Claude this week?"),
];

impl App {
    pub fn view_changes<'a>(&'a self, rows: &'a [service::Row]) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(rows.len() + 3).spacing(s.space_s).push(flow::top(art::tile("changes", 48.0), "Changes", "Each file, mail and event that I changed or wanted to change. What can be undone has a button.", None));
        if !self.history_problem.is_empty() {
            c = c.push(text::body(format!("The history cannot be read: {}", self.history_problem)));
        } else if rows.is_empty() {
            c = c.push(flow::empty("changes", "Nothing was changed yet", "When I create, move or change something for you, it stands here. I ask you before each change.", None));
        }
        // One card for each day.
        for day in rows.chunk_by(|a, b| time::day(a.1) == time::day(b.1)) {
            let mut l = widget::column::with_capacity(day.len() * 2);
            for (i, row) in day.iter().enumerate() {
                l = l.push_maybe((i > 0).then(widget::divider::horizontal::light)).push(view_change(row));
            }
            c = c.push(text::heading(time::day(day[0].1))).push(card(l, None));
        }
        c.into()
    }

    pub fn view_settings(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let narrow = self.core.is_condensed();
        let row = |n| widget::row::with_capacity(n).spacing(s.space_s).align_y(Alignment::Center);
        let note = |t: &'static str| Element::from(word(t));
        // A small picture of each look; the chosen one has its mark and its word.
        let looks = [("Like the desktop", "both"), ("Light", "light"), ("Dark", "dark")].into_iter().enumerate().map(|(i, (name, picture))| {
            let on = crate::LOOKS.get(i).is_some_and(|l| *l == self.look);
            let mark = widget::icon::from_name(if on { "radio-checked-symbolic" } else { "radio-symbolic" }).size(16);
            let words = widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(mark).push(if on { text::heading(name) } else { text::body(name) });
            press(widget::column::with_capacity(2).spacing(s.space_xs).push(art::look(picture)).push(words), format!("{name}{}", if on { ", chosen" } else { "" }), Length::Shrink, Message::Look(i))
        });
        let looks = grid(looks.collect(), if narrow { 1 } else { 3 });
        let folders = |l: &'_ [String], change: bool| {
            let mut c = widget::column::with_capacity(l.len() + 1).spacing(s.space_xs);
            if l.is_empty() {
                c = c.push(text::body("None"));
            }
            for f in l {
                // Several buttons with the same word: the name says which.
                let b = button::text("Remove").name(format!("Remove {f}")).on_press(Message::RemoveFolder(f.clone(), change));
                c = c.push(row(3).push(art::tile("files", 28.0)).push(text::body(f.clone()).width(Length::Fill)).push(b));
            }
            Element::from(c)
        };
        let folder_note = if self.folders_problem.is_empty() { note("When a request needs another folder, I ask you for it.") } else { text::caption(&self.folders_problem).into() };
        let folders = widget::column::with_capacity(6).spacing(s.space_s).push(labelled("I may read", folders(&self.folders.0, false))).push(widget::divider::horizontal::light()).push(labelled("I may change files, after your OK", folders(&self.folders.1, true))).push(folder_note);
        let has = |a: &str| self.areas.iter().any(|x| x == a);
        let mail = has("email").then(|| {
            let field = text_input("Your name", &self.signer).on_input(Message::Signer).on_submit(|_| Message::SaveSigner).width(Length::Fill);
            let line = row(2).push(field).push(button::standard("Save").name("Save the name").on_press(Message::SaveSigner));
            let about = if self.signer_note.is_empty() { "I sign with this name only, or with one that you write in the request. Without a name I leave it out." } else { &self.signer_note };
            part("Name under your mails", about, None, line.into())
        });
        // What is on and what is not: sign, name and word.
        let all = EXAMPLES.iter().map(|e| (e.0, e.1, has(e.0))).chain([("claude_logs", "Ask Claude", self.claude)]);
        let areas = all.map(|(area, name, on)| {
            let words = widget::column::with_capacity(2).width(Length::Fill).push(text::body(name)).push(word(if on { "On" } else { "Off" }));
            let mark = on.then(|| widget::icon::from_name("object-select-symbolic").size(16).icon());
            Element::from(widget::container(row(3).push(art::tile(area, 32.0)).push(words).push_maybe(mark)).padding(s.space_xs).width(Length::Fill).class(flow::ground()))
        });
        let mut areas = widget::column::with_capacity(2).spacing(s.space_s).push(grid(areas.collect(), if narrow { 1 } else { 3 }));
        areas = areas.push_maybe(has("claude_logs").then(|| note("Sessions with Claude: I can read what you and Claude wrote in AgentOS and in Claude Code. Chats of the Claude app are not in it. Lines that look like a key or a password are left out, and Claude itself never gets any of this.")));
        widget::column::with_capacity(8)
            .spacing(s.space_s)
            .push(flow::top(art::tile("settings", 48.0), "Settings", "How I look, and what I may use.", None))
            .push(part("Look", "", None, looks))
            .push_maybe((!self.look_problem.is_empty()).then(|| text::caption(&self.look_problem)))
            .push(part("Folders", "", None, folders.into()))
            .push_maybe(mail)
            .push(part("What I can use", "", None, areas.into()))
            .into()
    }
}

/// One change: what it was, when, for which request, and the way back.
fn view_change(row: &service::Row) -> Element<'_, Message> {
    let s = theme::spacing();
    let (id, t, action, target, state, result, can_undo, request) = row;
    let (words, sign) = match state.as_str() {
        "done" => ("Done", State::Done),
        "undone" => ("Undone", State::NotYet),
        "denied" => ("You said no", State::NotYet),
        "stopped" => ("Stopped before an answer", State::NotYet),
        "asked" => ("Waits for your answer", State::Waits),
        "running" => ("Running", State::Running),
        "failed" => ("Failed", State::Failed),
        "not answered" => ("Not answered", State::NotYet),
        _ => ("Not sure if it was done", State::Waits),
    };
    let head = if state == "done" || state == "undone" { result.clone() } else { format!("{}: {target}", action_word(action)) };
    let mut about = widget::column::with_capacity(4).spacing(s.space_xxxs).width(Length::Fill).push(selectable_text(head));
    if ["failed", "not answered", "unknown"].contains(&state.as_str()) {
        about = about.push(text::caption(result));
    }
    about = about.push(word(if request.starts_with("Undo: ") { time::ago(*t) } else { format!("{}  ·  {request}", time::ago(*t)) }));
    let row = widget::row::with_capacity(4).spacing(s.space_s).align_y(Alignment::Center).push(art::step(action, 32.0)).push(about).push_maybe((state != "done").then(|| badge(sign, words)));
    widget::container(row.push_maybe(can_undo.then(|| button::standard("Undo").on_press(Message::Undo(*id))))).padding([s.space_xs, s.space_s]).into()
}

pub fn action_word(action: &str) -> &str {
    match action {
        "files.create" => "Create",
        "files.write" => "Write",
        "files.edit" => "Edit",
        "files.move" => "Move",
        "files.copy" => "Copy",
        "files.compress" => "Pack",
        "files.extract" => "Unpack",
        "files.delete" => "Move to the trash",
        "undo.apply" => "Undo",
        "docs.create" => "Create a document",
        "docs.export" => "Export",
        "docs.edit" => "Edit a document",
        "docs.write" => "Add to a document",
        "docs.set" => "Change the look",
        "sheets.set" => "Change a cell",
        "web.find" => "Search the web",
        "web.open" => "Open a web page",
        "vault.get" => "Read a value of My data",
        "tabs.close" => "Close a web page",
        "page.click" => "Click in a web page",
        "page.type" => "Type into a web page",
        "page.fill" => "Fill in a web page",
        "email.create" => "Write an email draft",
        "email.send" => "Send a mail",
        "email.find" => "Look for mails",
        "email.get" => "Read a mail",
        "calendar.find" => "Look into the calendar",
        "files.find" => "Look for files",
        "files.get" => "Look at a file",
        "files.read" => "Read a file",
        "sheets.get" => "Read a table",
        "tabs.get" => "Read a web page",
        "ask" => "Ask you",
        "reply" => "Give the answer",
        "calendar.create" => "Add an event",
        "calendar.delete" => "Delete an event",
        a => a,
    }
}
