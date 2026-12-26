//! The pages beside a request: the first screen, workflows, changes, settings.

use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme::{self, Button};
use cosmic::widget::{self, button, radio, selectable_text, settings, text, text_input};

use crate::{App, Message, TO_CLAUDE, claude_button, service, time};

/// One example for each area: what it is called, and a request.
const EXAMPLES: [(&str, &str, &str); 6] = [
    ("files", "Files", "Find the newest PDF in my Downloads"),
    ("documents", "Documents", "Find the newest document in Documents and sum it up in three lines"),
    ("web", "Web", "How high is the Matterhorn? Look it up on the web"),
    ("email", "Email", "Which unread mails came today?"),
    ("calendar", "Calendar", "What is in my calendar tomorrow?"),
    ("claude_logs", "Sessions with Claude", "What did I do with Claude this week?"),
];

impl App {
    /// "What should I do?", with an example for each area that is switched on.
    pub fn view_new(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(9).spacing(s.space_xs).push(text::title4("What should I do?"));
        for (_, name, example) in EXAMPLES.iter().filter(|e| self.areas.iter().any(|a| a == e.0)) {
            let words = widget::column::with_capacity(2).push(text::caption(*name)).push(text::body(*example));
            let radius = theme::active().cosmic().radius_s();
            c = c.push(button::custom(words).name(format!("{name}: {example}")).class(Button::ListItem(radius)).padding([s.space_xs, s.space_s]).width(Length::Fill).on_press(Message::Example(example)));
        }
        c = c.push(text::caption(match self.folders.1.as_slice() {
            [] => "I ask you before every change, and before I use a new folder.".to_string(),
            f => format!("I ask you before every change, and before I use a new folder. I can change files in {}.", f.join(", ")),
        }));
        c.push_maybe(self.claude.then(|| text::caption(format!("\"Ask Claude\" is for tasks that I cannot do yet. Claude does it once, and then I can repeat it. {TO_CLAUDE}")))).into()
    }

    pub fn view_workflows<'a>(&'a self, list: &'a [service::Saved]) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(list.len() + 2).spacing(s.space_m).push(text::title4("Workflows"));
        if !self.workflows_problem.is_empty() {
            c = c.push(text::body(format!("The workflows cannot be read: {}", self.workflows_problem)));
        } else if list.is_empty() {
            c = c.push(text::body("Nothing is saved yet. When Claude does a web lookup for you, it writes down how, and the local model can repeat it."));
        }
        for (name, title, when, steps, used, good, wrong, state, asks, again) in list {
            let paused = state == "paused";
            let (icon, words) = match state.as_str() {
                "checked" => ("object-select-symbolic", "Checked: you marked an answer good."),
                "paused" => ("media-playback-pause-symbolic", "Paused: you marked an answer wrong, or switched it off. I do not use it."),
                _ => ("dialog-information-symbolic", "New: please check its first answers."),
            };
            let mut about = widget::column::with_capacity(8)
                .spacing(s.space_xs)
                .push(text::heading(title))
                .push(widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center).push(widget::icon::from_name(icon).size(16).icon()).push(text::body(words)))
                .push(text::caption(when))
                .push(selectable_text(steps).size(12.0));
            for (id, question, _, kept) in asks {
                let row = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center);
                about = about.push(if kept.is_empty() {
                    row.push(text::body(format!("{question} I ask you each time.")).width(Length::Fill))
                } else {
                    row.push(text::body(format!("{question} Always: {kept}")).width(Length::Fill)).push(button::text("Ask me each time").on_press(Message::AskAgain(name.clone(), id.clone())))
                });
            }
            about = about.push(text::caption(format!("Used {used} time{} by the local model. You marked {good} good and {wrong} wrong.", if *used == 1 { "" } else { "s" })));
            let mut buttons: Vec<Element<'a, Message>> = vec![button::standard("Runs").name(format!("Runs of {title}")).on_press(Message::Runs(name.clone(), title.clone())).into()];
            if paused && self.claude && !again.is_empty() {
                let b = button::standard("Let Claude improve it").on_press(Message::Improve(again.clone()));
                about = about.push(text::caption(format!("Claude does this request again: {again}")));
                buttons.push(claude_button(b));
            }
            buttons.push(if paused { button::standard("Use it again").on_press(Message::State(name.clone(), "new")) } else { button::standard("Pause").on_press(Message::State(name.clone(), "paused")) }.into());
            buttons.push(button::standard("Remove").on_press(Message::Forget(name.clone())).into());
            about = about.push(widget::flex_row(buttons).row_spacing(s.space_xxs).column_spacing(s.space_xs));
            c = c.push(widget::container(about).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None)));
        }
        if !self.sites.is_empty() {
            c = c.push(text::title4("Web sites")).push(text::caption("What I learned about forms while I filled them. No value of yours stands here."));
        }
        for (host, what) in &self.sites {
            let about = widget::column::with_capacity(3).spacing(s.space_xs).push(text::heading(host)).push(selectable_text(what).size(12.0)).push(button::standard("Remove").on_press(Message::ForgetSite(host.clone())));
            c = c.push(widget::container(about).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None)));
        }
        c.into()
    }

    pub fn view_changes<'a>(&'a self, rows: &'a [service::Row]) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(rows.len() + 2).spacing(s.space_m).push(text::title4("Changes"));
        if !self.history_problem.is_empty() {
            c = c.push(text::body(format!("The history cannot be read: {}", self.history_problem)));
        } else if rows.is_empty() {
            c = c.push(text::body("No file was changed yet."));
        }
        for (id, t, action, target, state, result, can_undo, request) in rows {
            let words = match state.as_str() {
                "done" => "Done",
                "undone" => "Done, then undone",
                "denied" => "You said no",
                "stopped" => "Stopped before an answer",
                "asked" => "Waits for your answer",
                "running" => "Running",
                "failed" => "Failed",
                "not answered" => "Not answered",
                _ => "Not sure if it was done",
            };
            let head = if state == "done" || state == "undone" { result.clone() } else { format!("{}: {target}", action_word(action)) };
            let mut about = widget::column::with_capacity(3).spacing(s.space_xxxs).width(Length::Fill).push(selectable_text(head)).push(text::caption(format!("{}. {words}.", time::ago(*t))));
            if ["failed", "not answered", "unknown"].contains(&state.as_str()) {
                about = about.push(text::caption(result));
            }
            if !request.starts_with("Undo: ") {
                about = about.push(text::caption(format!("Request: {request}")));
            }
            let row = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(about);
            c = c.push(row.push_maybe(can_undo.then(|| button::standard("Undo").on_press(Message::Undo(*id)))));
        }
        c.into()
    }

    pub fn view_settings(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let mut look = settings::section().title("Look");
        for (i, name) in ["Like the desktop", "Light", "Dark"].into_iter().enumerate() {
            look = look.add(radio(text::body(name), i, crate::LOOKS.iter().position(|l| *l == self.look), Message::Look));
        }
        let folders = |title: &'static str, l: &'_ [String], change: bool| {
            let mut c = settings::section().title(title);
            if l.is_empty() {
                c = c.add(text::body("None"));
            }
            for f in l {
                // Several buttons with the same word: the name says which.
                let b = button::standard("Remove").name(format!("Remove {f}")).on_press(Message::RemoveFolder(f.clone(), change));
                c = c.add(widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(text::body(f.clone()).width(Length::Fill)).push(b));
            }
            c
        };
        let row = |name: &'static str, value: String| settings::item(name, text::body(value));
        let on: Vec<String> = EXAMPLES.iter().filter(|e| self.areas.iter().any(|a| a == e.0)).map(|e| e.1.to_string()).collect();
        let mail = self.areas.iter().any(|a| a == "email").then(|| {
            let field = text_input("Your name", &self.signer).on_input(Message::Signer).on_submit(|_| Message::SaveSigner).width(Length::Fill);
            let line = widget::row::with_capacity(2).spacing(s.space_s).align_y(Alignment::Center).push(field).push(button::standard("Save").name("Save the name").on_press(Message::SaveSigner));
            let about = if self.signer_note.is_empty() { "I sign with this name only, or with one that you write in the request. Without a name I leave it out." } else { &self.signer_note };
            settings::section().title("Name under your mails").add(line).add(text::caption(about))
        });
        widget::column::with_capacity(10)
            .spacing(s.space_m)
            .push(text::title4("Settings"))
            .push(look)
            .push_maybe((!self.look_problem.is_empty()).then(|| text::caption(&self.look_problem)))
            .push(folders("Folders that I may read", &self.folders.0, false))
            .push(folders("Folders where I may change files, after your OK", &self.folders.1, true))
            .push(text::caption("When a request needs another folder, I ask you for it."))
            .push_maybe((!self.folders_problem.is_empty()).then(|| text::caption(&self.folders_problem)))
            .push_maybe(mail)
            .push(settings::section().title("Switched on").add(row("Areas", if on.is_empty() { "None".into() } else { on.join("\n") })).add(row("Ask Claude", if self.claude { "On" } else { "Off" }.into())))
            .push_maybe(self.areas.iter().any(|a| a == "claude_logs").then(|| text::caption("Sessions with Claude: I can read what you and Claude wrote in AgentOS and in Claude Code. Chats of the Claude app are not in it. Lines that look like a key or a password are left out, and Claude itself never gets any of this.")))
            .into()
    }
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
        "calendar.create" => "Add an event",
        "calendar.delete" => "Delete an event",
        a => a,
    }
}
