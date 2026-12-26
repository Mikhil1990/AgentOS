//! "My data": the values of the user that requests put into web pages (D104). A normal value comes from the
//! service. A secret one goes only between this window and the keyring; the service hears its key.

use std::io::Write;
use std::process::{Command, Stdio};

use cosmic::app::Task;
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::theme;
use cosmic::widget::{self, button, checkbox, selectable_text, text, text_input};

use crate::{App, Message, art, flow, service};

/// As in the service.
const SERVICE: &str = "agentos-vault";
const MIN_SECRET: usize = 6;

/// What is typed for one entry.
#[derive(Default)]
pub struct Form {
    /// The entry that is changed; `None` = a new one.
    pub old: Option<String>,
    pub key: String,
    pub value: String,
    pub secret: bool,
}

#[derive(Default)]
pub struct Data {
    pub rows: Vec<service::Datum>,
    pub problem: String,
    /// A secret value that the user wants to see: key and value.
    pub seen: Option<(String, String)>,
    pub form: Option<Form>,
    /// "Remove" was pressed once for this key.
    pub removing: String,
    /// A file with such values, and its keys.
    pub offer: Option<(String, Vec<(String, bool)>)>,
    /// Keys of the offer that the user does not want here.
    pub left_out: Vec<String>,
    pub note: String,
}

/// Secret values are in some of these, so none is ever printed.
#[derive(Clone)]
pub enum Say {
    Rows(Result<(String, Vec<service::Datum>), String>),
    Offer(Result<(String, Vec<(String, bool)>), String>),
    See(String),
    Seen(String, Option<String>),
    Hide,
    New,
    Change(String),
    Key(String),
    Value(String),
    Secret(bool),
    Save,
    /// What came of it.
    Done(Result<String, String>),
    Cancel,
    Remove(String),
    AskSites(String),
    Take,
    /// This key of the offer is wanted or not.
    Want(String, bool),
    NotNow,
    /// The secret value of a question goes into the keyring; then whether it is there.
    Card(usize),
    CardSaved(usize, Result<(), String>),
}

impl std::fmt::Debug for Say {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("My data")
    }
}

fn say(s: Say) -> Message {
    Message::Data(s)
}

/// From now on other programs of the user cannot read the memory of this window. Not at the start, because the
/// desktop then does not tell it whether it is dark.
pub fn lock() {
    // SAFETY: a flag of this process; no memory is touched.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        eprintln!("the memory of this window is not locked");
    }
}

/// `secret-tool` may open a window of the desktop that unlocks the keyring, so nothing waits for it here.
async fn tool(args: Vec<String>, input: String) -> Option<String> {
    let run = move || {
        let mut c = Command::new("secret-tool").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        c.stdin.take()?.write_all(input.as_bytes()).ok()?;
        let out = c.wait_with_output().ok()?;
        out.status.success().then(|| String::from_utf8(out.stdout).ok())?
    };
    tokio::task::spawn_blocking(run).await.ok()?
}

fn args(what: &str, key: &str, kind: &str) -> Vec<String> {
    let mut l = vec![what.to_string()];
    if what == "store" {
        l.push(format!("--label=AgentOS: {key}"));
    }
    l.extend(["service", SERVICE, "key", key, "kind", kind].map(String::from));
    l
}

fn too_short(value: &str) -> bool {
    value.chars().filter(|c| c.is_alphanumeric()).count() < MIN_SECRET
}

/// Into the keyring, and only then the service hears that it is there.
async fn save_secret(a: service::AgentProxy<'static>, key: String, value: String) -> Result<(), String> {
    if too_short(&value) {
        return Err(format!("A secret value needs at least {MIN_SECRET} letters or digits. A shorter one could not be found in the text of a page to hide it."));
    }
    tool(args("store", &key, "secret"), value).await.ok_or("The keyring of your desktop did not take it.")?;
    // The same key as a normal value would be read by the models.
    let _ = tool(args("clear", &key, "normal"), String::new()).await;
    if a.data_written(&key).await.map_err(service::plain)? { Ok(()) } else { Err("It cannot be found in the keyring.".into()) }
}

/// The keys of an offer without those that the user left out.
fn wanted(keys: &[(String, bool)], left_out: &[String]) -> Vec<String> {
    keys.iter().map(|k| k.0.clone()).filter(|k| !left_out.contains(k)).collect()
}

/// A key from what the user typed.
fn as_key(t: &str) -> String {
    let t: String = t.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    t.split_whitespace().collect::<Vec<_>>().join("_")
}

impl App {
    pub fn read_data(&self) -> Task<Message> {
        Task::batch([self.call(|a| async move { a.my_data().await }, |r| say(Say::Rows(r))), self.call(|a| async move { a.data_offer().await }, |r| say(Say::Offer(r)))])
    }

    fn secret<T: Send + 'static, F>(&self, f: impl FnOnce(service::AgentProxy<'static>) -> F, done: impl FnOnce(Result<T, String>) -> Message + Send + 'static) -> Task<Message>
    where
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        match &self.agent {
            Some(a) => {
                let f = f(a.clone());
                cosmic::task::future(async move { done(f.await) })
            }
            None => cosmic::task::message(done(Err("The AgentOS service is not running.".into()))),
        }
    }

    pub fn on_data(&mut self, s: Say) -> Task<Message> {
        let d = &mut self.data;
        match s {
            Say::Rows(Ok((problem, rows))) => (d.problem, d.rows) = (problem, rows),
            Say::Rows(Err(e)) => d.problem = e,
            Say::Offer(r) => d.offer = r.ok().filter(|o| !o.1.is_empty()),
            Say::See(key) => {
                return cosmic::task::future(async move {
                    let v = tool(args("lookup", &key, "secret"), String::new()).await;
                    say(Say::Seen(key, v))
                });
            }
            Say::Seen(key, Some(v)) => d.seen = Some((key, v)),
            Say::Seen(_, None) => d.note = "The keyring did not give the value.".into(),
            Say::Hide => d.seen = None,
            Say::New => (d.form, d.note) = (Some(Form::default()), String::new()),
            Say::Change(key) => {
                let Some((_, secret, value, _)) = d.rows.iter().find(|r| r.0 == key) else { return Task::none() };
                // The field of a secret one is empty: the new value is typed whole.
                d.form = Some(Form { old: Some(key.clone()), key, value: value.clone(), secret: *secret });
                (d.seen, d.note) = (None, String::new());
            }
            Say::Key(t) => d.form.iter_mut().for_each(|f| f.key.clone_from(&t)),
            Say::Value(t) => d.form.iter_mut().for_each(|f| f.value.clone_from(&t)),
            Say::Secret(on) => d.form.iter_mut().for_each(|f| f.secret = on),
            Say::Cancel => (d.form, d.removing) = (None, String::new()),
            Say::Save => {
                let Some(f) = &d.form else { return Task::none() };
                let (key, value, secret) = (as_key(&f.key), f.value.trim().to_string(), f.secret);
                let twice = f.old.is_none() && d.rows.iter().any(|r| r.0 == key);
                if key.is_empty() || value.is_empty() || twice {
                    d.note = if twice { format!("{key} is saved already. Change it in the list.") } else { "It needs a name and a value.".into() };
                    return Task::none();
                }
                let said = format!("Saved: {key}.");
                return if secret {
                    self.secret(move |a| save_secret(a, key, value), move |r| say(Say::Done(r.map(|()| said))))
                } else {
                    self.call(move |a| async move { a.set_data(&key, &value).await }, move |r| say(Say::Done(r.map(|()| said))))
                };
            }
            Say::Done(Ok(t)) => {
                (d.form, d.seen, d.removing, d.note) = (None, None, String::new(), t);
                return self.read_data();
            }
            Say::Done(Err(e)) => d.note = format!("That did not work: {e}"),
            Say::Remove(key) if d.removing != key => d.removing = key,
            Say::Remove(key) => {
                let said = format!("Removed: {key}.");
                return self.call(move |a| async move { a.forget_data(&key).await }, move |r| say(Say::Done(r.map(|_| said))));
            }
            Say::AskSites(key) => {
                let said = format!("I ask again before a site gets {key}.");
                return self.call(move |a| async move { a.ask_again_for(&key).await }, move |r| say(Say::Done(r.map(|()| said))));
            }
            Say::Want(key, on) => {
                d.left_out.retain(|k| *k != key);
                d.left_out.extend((!on).then_some(key));
            }
            Say::Take => {
                let Some((_, keys)) = d.offer.take() else { return Task::none() };
                let keys = wanted(&keys, &d.left_out);
                return self.call(move |a| async move { a.take_data(keys).await }, |r| say(Say::Done(r.map(|n| format!("Saved: {n} values. The file is as it was.")))));
            }
            Say::NotNow => d.offer = None,
            Say::Card(i) => {
                let Some(q) = self.question(i, 0) else { return Task::none() };
                let (Some(key), value) = (q.options.first().cloned(), q.reply.trim().to_string()) else { return Task::none() };
                if value.is_empty() {
                    return Task::none();
                }
                return self.secret(move |a| save_secret(a, key, value), move |r| say(Say::CardSaved(i, r)));
            }
            Say::CardSaved(i, Ok(())) => {
                let Some(q) = self.question(i, 0) else { return Task::none() };
                (q.reply, q.picked) = (String::new(), Some("saved".into()));
                return cosmic::Application::update(self, Message::Answer(i));
            }
            Say::CardSaved(i, Err(e)) => self.entries[i].problem = Some(format!("The value was not saved: {e}")),
        }
        Task::none()
    }

    pub fn view_data(&self) -> Element<'_, Message> {
        let s = theme::spacing();
        let d = &self.data;
        let row = |n| widget::row::with_capacity(n).spacing(s.space_xs).align_y(Alignment::Center);
        let card = |c| widget::container(c).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None));
        let part = |n| widget::column::with_capacity(n).spacing(s.space_xs);
        let mut c = widget::column::with_capacity(d.rows.len() + 7).spacing(s.space_m).push(flow::top(art::tile("vault", 48.0), "My data", "What you tell me once, I use again in web pages.", (d.form.is_none() && !d.rows.is_empty()).then(|| button::standard("Add a value").leading_icon(widget::icon::from_name("list-add-symbolic").size(16)).on_press(say(Say::New)).into())));
        let safe = widget::column::with_capacity(3).spacing(s.space_xxs).push(text::body("It stands in the keyring of your desktop.")).push(text::body("The models get the names, not the values: a normal value goes to Claude only after your yes.")).push(text::body("A secret one never goes to a model, and to a site only after your yes for that site."));
        c = c.push(widget::container(row(2).push(widget::icon::from_name("channel-secure-symbolic").size(20).icon()).push(safe.width(Length::Fill))).padding(s.space_s).width(Length::Fill).class(flow::ground()));
        c = c.push_maybe((!d.problem.is_empty()).then(|| text::body(&d.problem))).push_maybe((!d.note.is_empty()).then(|| text::body(&d.note)));
        if let Some((path, keys)) = &d.offer {
            let n = wanted(keys, &d.left_out).len();
            let box_of = |k: &(String, bool)| {
                let key = k.0.clone();
                checkbox(!d.left_out.contains(&k.0)).label(if k.1 { format!("{key} (secret)") } else { key.clone() }).on_toggle(move |on| say(Say::Want(key.clone(), on))).into()
            };
            let about = part(6)
                .push(text::heading("Values in a file of yours"))
                .push(text::body(format!("{path} has {} values that are not saved here.", keys.len())))
                .push(widget::flex_row(keys.iter().map(box_of).collect()).column_spacing(s.space_m).row_spacing(s.space_xxs))
                .push(text::caption("Claude sees the names, not the values: leave out a name that tells too much. The file stays as it is."))
                .push(row(2).push(button::standard(format!("Save {n} here")).on_press_maybe((n > 0).then(|| say(Say::Take)))).push(button::text("Not now").on_press(say(Say::NotNow))));
            c = c.push(card(about));
        }
        match &d.form {
            Some(f) if f.old.is_none() => c = c.push(widget::container(self.view_form(f)).padding(s.space_s).width(Length::Fill).class(crate::process::surface(None))),
            _ if d.rows.is_empty() => {
                let add = button::standard("Add a value").leading_icon(widget::icon::from_name("list-add-symbolic").size(16)).on_press(say(Say::New));
                c = c.push(flow::empty("vault", "Nothing is saved yet", "Save your city, your phone number or your notice period here, and I fill them into forms for you.", Some(add.into())));
            }
            _ => {}
        }
        // One list: the name and the value on the left, what can be done on the right.
        let mut l = widget::column::with_capacity(d.rows.len() * 2);
        for (i, (key, secret, value, sites)) in d.rows.iter().enumerate() {
            l = l.push_maybe((i > 0).then(widget::divider::horizontal::light));
            if let Some(f) = d.form.as_ref().filter(|f| f.old.as_ref() == Some(key)) {
                l = l.push(widget::container(self.view_form(f)).padding(s.space_s));
                continue;
            }
            let seen = d.seen.as_ref().filter(|x| x.0 == *key).map(|x| x.1.as_str());
            let shown = if *secret { seen.unwrap_or("Secret, not shown") } else { value };
            // Several buttons with the same word: the name says which.
            let b = |word: &'static str, to| button::text(word).name(format!("{word} {key}")).on_press(say(to));
            let see = secret.then(|| if seen.is_some() { b("Hide", Say::Hide) } else { b("Show", Say::See(key.clone())) });
            let name = row(2).push(text::caption_heading(crate::start::words(key))).push_maybe(secret.then(|| widget::icon::from_name("channel-secure-symbolic").size(14).icon()));
            let mut about = widget::column::with_capacity(4).spacing(s.space_xxxs).width(Length::Fill).push(name).push(selectable_text(shown));
            if *secret {
                about = about.push(if sites.is_empty() {
                    crate::process::word("No site may get it yet.")
                } else {
                    row(2).push(widget::container(crate::process::word(format!("May go to: {}", sites.join(", ")))).width(Length::Fill)).push(b("Ask me again", Say::AskSites(key.clone()))).into()
                });
            }
            let line: Element<'_, Message> = if d.removing == *key {
                let ask = row(3).push(text::body(format!("Remove {}? It cannot be undone.", crate::start::words(key))).width(Length::Fill)).push(button::destructive("Remove").on_press(say(Say::Remove(key.clone())))).push(button::text("Keep").on_press(say(Say::Cancel)));
                part(2).push(about).push(ask).into()
            } else {
                let buttons = row(3).push_maybe(see).push(b("Change", Say::Change(key.clone()))).push(b("Remove", Say::Remove(key.clone())));
                if self.core.is_condensed() { part(2).push(about).push(buttons).into() } else { row(2).push(about).push(buttons).into() }
            };
            l = l.push(widget::container(line).padding([s.space_xs, s.space_s]));
        }
        c.push_maybe((!d.rows.is_empty()).then(|| crate::process::card(l, None))).into()
    }

    fn view_form<'a>(&'a self, f: &'a Form) -> Element<'a, Message> {
        let s = theme::spacing();
        let mut c = widget::column::with_capacity(5).spacing(s.space_xs);
        c = match &f.old {
            Some(k) => c.push(text::heading(crate::start::words(k))),
            None => c.push(text_input("Name, such as notice period", &f.key).on_input(|t| say(Say::Key(t))).width(Length::Fill)),
        };
        let value = if f.secret { text_input::secure_input("Value", &f.value, None, true) } else { text_input("Value", &f.value) };
        c = c.push(value.on_input(|t| say(Say::Value(t))).on_submit(|_| say(Say::Save)).width(Length::Fill));
        c = c.push_maybe(f.old.is_none().then(|| checkbox(f.secret).label("Secret, such as the number of an ID or passport").on_toggle(|b| say(Say::Secret(b)))));
        c.push(widget::row::with_capacity(2).spacing(s.space_xs).push(button::suggested("Save").on_press(say(Say::Save))).push(button::text("Cancel").on_press(say(Say::Cancel)))).into()
    }

    /// A question for a secret value: its field shows dots, and its answer goes into the keyring only.
    pub fn view_secret<'a>(&self, i: usize, q: &'a crate::request::Asked) -> Element<'a, Message> {
        let s = theme::spacing();
        let key = q.options.first().map_or("", String::as_str);
        let row = || widget::row::with_capacity(2).spacing(s.space_xs).align_y(Alignment::Center);
        let field = text_input::secure_input("The value", &q.reply, None, true).on_input(move |t| Message::Reply(i, 0, t)).on_submit(move |_| say(Say::Card(i))).width(Length::Fill);
        widget::column::with_capacity(4)
            .spacing(s.space_xs)
            .push(selectable_text(&q.text))
            .push(row().push(field).push(button::suggested("Save").on_press_maybe((!q.reply.trim().is_empty()).then(|| say(Say::Card(i))))))
            .push(text::caption(format!("It goes into the keyring of your desktop as {key}, and no model gets it. Before a site gets it, I ask you.")))
            .push(button::text("I do not give it").on_press(Message::Pick(i, 0, String::new())))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_keys_can_be_left_out() {
        let keys = ["city", "born_in_riverton"].map(|k| (k.to_string(), false));
        assert_eq!(wanted(&keys, &["born_in_riverton".to_string()]), ["city"]);
    }

    #[test]
    fn a_name_becomes_a_key() {
        assert_eq!([" Notice period (days) ", "PAN", "city", "--"].map(as_key), ["notice_period_days", "pan", "city", ""]);
    }

    #[test]
    fn a_secret_is_never_printed_or_on_a_command_line() {
        assert!(!format!("{:?}", say(Say::Value("X1234567".into()))).contains("X123"));
        assert_eq!(args("store", "id_number", "secret").join(" "), "store --label=AgentOS: id_number service agentos-vault key id_number kind secret");
        assert!(too_short("12-34 5") && !too_short("12-34 56"));
    }
}
