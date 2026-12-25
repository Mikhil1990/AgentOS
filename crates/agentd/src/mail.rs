//! Email through Himalaya: finding and reading, drafts, and sending a draft. What a mail says is
//! text from a stranger. Reading never marks a mail as read.

use std::sync::atomic::AtomicBool;

use agentos_core::format::fmt_size;
use agentos_core::types::{Data, Ordered, Outcome, Scalar};
use serde_json::Value;

use crate::actions::{Actions, Done, MAX_CHARS, MAX_ROWS, arg, blank, err, first, fold, near, part, plain};
use crate::changes::{Op, Plan, Undo, bad, row, visible};
use crate::html;
use crate::tool::{Broken, Trouble, digest};

/// The whole text of a mail must fit into the question.
const MAX_SENT: usize = 20_000;
const HINT_NO_MAIL: &str = "There is no such mail now. Call email.find and use its handle.";

#[derive(Debug, Clone, PartialEq)]
pub enum Mail {
    /// `thread`: the ids of the mail that is answered and of those before it.
    Draft { to: String, subject: String, body: String, thread: Vec<String> },
    /// `raw` is what goes out, byte for byte.
    Send { id: String, raw: Vec<u8> },
}

/// What the model and the user hear when a helper program did not do it.
pub fn trouble(t: Trouble) -> Done {
    let (code, text) = match t {
        Trouble::Broken(Broken::Cancelled) => return plain(err("unavailable", Some("The user stopped it."))),
        Trouble::Broken(Broken::Late) => return plain(err("unavailable", Some("The server did not answer in time. The same call again will not help: use since=week or other words, or tell the user."))),
        Trouble::Broken(e) => ("".into(), format!("{e:?}")),
        Trouble::Said { code, text } => (code, text),
    };
    let l = text.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| l.contains(w));
    let (e, hint) = match code.as_str() {
        "message-not-found" => ("not_found", HINT_NO_MAIL),
        "event-not-found" => ("not_found", "There is no such event now. Call calendar.find and use its handle."),
        "mailbox-not-found" => ("not_found", "The mail account has no such folder. Tell the user."),
        "recipient-refused" => ("invalid_arg", "The mail server refused a receiver, so nothing was sent to anyone. Tell the user to check the addresses."),
        _ if has(&["authenticat", "login", "password", "401"]) => ("unavailable", "The server refused the login. Tell the user to check the account."),
        _ if has(&["connect", "dns", "resolve", "lookup", "unreachable", "timed out", "closed"]) => ("unavailable", "The server cannot be reached, or this computer is offline. Tell the user."),
        _ if has(&["403", "forbidden", "permission", "insufficient"]) => ("unavailable", "The account does not allow this. Tell the user."),
        "calendar-default-missing" => ("unavailable", "The settings of Calendula name no main calendar (calendar.default). Tell the user."),
        // The code is the tool's own word, never text of a server or a mail.
        c if !c.is_empty() && c.len() < 60 && c.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') => {
            let hint = format!("It did not work, and the program gave the reason “{c}”. Tell the user.");
            return Done { full: format!("{code} {text}"), ..plain(err("unavailable", Some(&hint))) };
        }
        _ => ("unavailable", "It did not work, and no known reason was given. The history has the full error. Tell the user."),
    };
    Done { full: format!("{code} {text}"), ..plain(err(e, Some(hint))) }
}

/// `Anna Test <anna@example.org>`
fn person(v: &Value) -> String {
    let (name, mail) = (v["name"].as_str().unwrap_or("").trim(), v["email"].as_str().unwrap_or("?"));
    if name.is_empty() || name == mail { mail.to_string() } else { format!("{name} <{mail}>") }
}

fn people(v: &Value) -> String {
    v.as_array().into_iter().flatten().map(person).collect::<Vec<_>>().join(", ")
}

/// The words of a search, each in quotes: nothing the model writes becomes a search order.
fn quoted(query: &str) -> Vec<String> {
    let fields = ["from", "to", "subject", "body", "cc"];
    query
        .split(|c: char| c.is_whitespace() || c == '"' || c == '\\' || c == '*')
        .map(|w| w.split_once(':').filter(|(f, _)| fields.contains(&f.to_lowercase().as_str())).map_or(w, |(_, r)| r))
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(|w| format!("\"{w}\""))
        .collect()
}

/// Second try: words that only start so. Letters and digits only, so they need no quotes.
fn starts(words: &[String]) -> Option<Vec<String>> {
    let w: Vec<&str> = words.iter().map(|w| w.trim_matches('"')).collect();
    w.iter().all(|w| w.chars().count() > 2 && w.chars().all(char::is_alphanumeric)).then(|| w.iter().map(|w| format!("{w}*")).collect())
}

/// `Name <a@b.org>` or `a@b.org`, more than one with commas.
fn receivers(to: &str) -> Result<String, Done> {
    let no = || bad("to must be an email address, as name@example.org. Look for it with email.find, or ask the user. Do not guess it.");
    let mut out = Vec::new();
    for one in to.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        let (name, mail) = match one.strip_suffix('>').and_then(|o| o.rsplit_once('<')) {
            Some((n, m)) => (n.trim().trim_matches('"').trim(), m.trim()),
            None => ("", one),
        };
        let ok = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.ends_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-'".contains(c));
        let (user, host) = mail.split_once('@').ok_or_else(no)?;
        if !ok(user) || !ok(host) || !host.contains('.') || name.chars().any(|c| c.is_control() || "<>@\"\\()".contains(c)) {
            return Err(no());
        }
        out.push(if name.is_empty() { mail.to_string() } else { format!("{name} <{mail}>") });
    }
    if out.is_empty() { Err(no()) } else { Ok(out.join(", ")) }
}

/// The text of a mail: its plain part, else its HTML part as text.
fn body(v: &Value) -> String {
    match v["text"].as_str().filter(|t| !t.trim().is_empty()) {
        Some(t) => t.replace('\r', ""),
        None => html::text(v["html"].as_str().unwrap_or("")),
    }
}

/// Everything but the two bodies: name and size.
fn files(v: &Value) -> Vec<String> {
    let (mut plain, mut web) = (false, false);
    let mut out = Vec::new();
    for p in v["parts"].as_array().into_iter().flatten() {
        let mime = p["mime"].as_str().unwrap_or("");
        let seen = match (p["role"].as_str(), mime) {
            (Some("body"), "text/plain") => &mut plain,
            (Some("body"), "text/html") => &mut web,
            _ => &mut true,
        };
        if !std::mem::replace(seen, true) {
            continue;
        }
        let name = p["filename"].as_str().map_or_else(|| format!("without a name ({mime})"), str::to_string);
        out.push(format!("{name}, {}", fmt_size(p["size"].as_u64().unwrap_or(0))));
    }
    out
}

fn text(k: &str, v: impl Into<String>) -> (String, Scalar) {
    (k.to_string(), Scalar::Text(v.into().chars().take(MAX_CHARS).collect()))
}

impl Actions {
    fn himalaya(&self, args: &[&str], input: &[u8]) -> Result<Value, Done> {
        let Some(m) = &self.mail else { return Err(plain(err("unavailable", Some("Email is not set up. Tell the user.")))) };
        m.json(args, input, &self.cancel).map_err(trouble)
    }

    fn raw(&self, folder: &str, id: &str) -> Result<Vec<u8>, Done> {
        let Some(m) = &self.mail else { return Err(plain(err("unavailable", None))) };
        m.bytes(&["message", "read", "--raw", "-m", folder, "--", id], &[], &self.cancel).map_err(|_| plain(err("not_found", Some(HINT_NO_MAIL))))
    }

    /// Folder and id of a mail.
    fn mail_of(&self, v: &str) -> Result<(String, String), Done> {
        self.key_of('m', v).and_then(|k| k.split_once('\n').map(|(f, i)| (f.to_string(), i.to_string()))).ok_or_else(|| plain(err("not_found", Some(HINT_NO_MAIL))))
    }

    /// One row of a list. In `sent` and `drafts` the receiver counts, not the user.
    fn mail_row(&self, folder: &str, e: &Value) -> Ordered<Scalar> {
        let subject = e["subject"].as_str().unwrap_or("").trim().to_string();
        let h = self.handle_for('m', &format!("{folder}\n{}", e["id"].as_str().unwrap_or("")));
        self.call_it(&h, &format!("“{subject}”"));
        let who = if folder == "inbox" { text("from", people(&e["from"])) } else { text("to", people(&e["to"])) };
        let mut r = vec![text("h", h), who, text("subject", subject)];
        if let Some(d) = e["date"].as_str().and_then(|d| self.clock.local(d)) {
            r.push(text("date", self.clock.named(&d)));
        }
        if folder == "inbox" {
            let read = e["flags"].as_array().into_iter().flatten().any(|f| f["iana"].as_str() == Some("seen"));
            r.push(text("unread", if read { "no" } else { "yes" }));
        } else {
            r.push(text("folder", folder));
        }
        Ordered(r)
    }

    pub fn email_find(&self, args: &[(String, String)]) -> Done {
        let folders: Vec<&str> = match arg(args, "folder") {
            Some("all") => vec!["inbox", "sent", "drafts"],
            Some(f) => vec![f],
            None => vec!["inbox"],
        };
        let mut words = quoted(arg(args, "query").unwrap_or(""));
        let mut filter = Vec::new();
        // "Any unread mail?" is about the mark, not about the word.
        if arg(args, "unread") == Some("yes") || words == ["\"unread\""] {
            words.retain(|w| w != "\"unread\"");
            filter.push("is:unread".to_string());
        }
        match arg(args, "since") {
            Some("today") => filter.push("date:today".into()),
            Some("week") => filter.push("date:7d..".into()),
            _ => {}
        }
        let limit = arg(args, "limit").and_then(|l| l.parse().ok()).unwrap_or(MAX_ROWS).clamp(1, MAX_ROWS);
        let size = limit.to_string();
        let look = |words: &[String], days: Option<&str>| -> Result<(Vec<(&str, Value)>, u64, bool), Done> {
            let (mut found, mut total, mut broken) = (Vec::new(), 0, false);
            let days = days.map(|d| format!("date:{d}d.."));
            for f in &folders {
                let q = words.iter().chain(&filter).chain(&days).cloned().collect::<Vec<_>>().join(" ");
                let r = if q.is_empty() { self.himalaya(&["envelope", "list", "-m", f, "-s", &size], &[]) } else { self.himalaya(&["envelope", "search", "-m", f, "-s", &size, "--sort", "newest-first", "--", &q], &[]) };
                let v = match r {
                    // Not every account has all three.
                    Err(d) if folders.len() > 1 && d.shown.error.as_deref() == Some("not_found") => continue,
                    r => r?,
                };
                let l = v["envelopes"].as_array().cloned().unwrap_or_default();
                total += v["total"].as_u64().unwrap_or(l.len() as u64).max(l.len() as u64);
                broken |= v["errors"].as_array().is_some_and(|e| !e.is_empty());
                found.extend(l.into_iter().map(|e| (*f, e)));
            }
            Ok((found, total, broken))
        };
        // A server may have to give every mail that fits before the newest are known: 60 s were not
        // enough for the unread ones among 50,000. So the last days come first.
        let steps: &[Option<&str>] = if words.is_empty() && filter.is_empty() || arg(args, "since").is_some() { &[None] } else { &[Some("7"), Some("60"), None] };
        let mut r = (Vec::new(), 0, false);
        let mut only: Option<&str> = None;
        for days in steps {
            match look(&words, *days) {
                Ok(x) => (r, only) = (x, *days),
                // What the days before have given is better than nothing.
                Err(d) if r.0.is_empty() || d.shown.hint.as_deref() == Some("The user stopped it.") => return d,
                Err(_) => break,
            }
            if r.0.len() >= limit {
                break;
            }
        }
        if let (true, Some(w)) = (r.0.is_empty() && !words.is_empty(), starts(&words)) {
            r = look(&w, None).unwrap_or(r);
        }
        let (mut found, total, broken) = r;
        if found.is_empty() {
            return plain(err("not_found", Some("No mail has all these words. Use fewer words, another folder, or tell the user.")));
        }
        found.sort_by_key(|(_, e)| std::cmp::Reverse(e["date"].as_str().and_then(|d| self.clock.seconds(d)).unwrap_or(0)));
        found.truncate(limit);
        let more = (total as usize).saturating_sub(found.len());
        let rows = found.iter().map(|(f, e)| self.mail_row(f, e)).collect();
        let mut hint = broken.then(|| "Some mails could not be read and are not in this list. Tell the user.".to_string());
        if let Some(d) = only {
            // Not a count of all: older ones were not looked for.
            hint = Some(format!("{}These are from the last {d} days only; there may be older ones, so do not give a total.", hint.map(|h| h + " ").unwrap_or_default()));
        }
        plain(Outcome { data: Some(Data::Rows(rows)), more: (more > 0).then_some(more as u32), hint, ..blank(true) })
    }

    pub fn email_get(&self, args: &[(String, String)]) -> Done {
        let h = arg(args, "message").unwrap_or("").trim().to_string();
        let v = match self.mail_of(&h).and_then(|(f, id)| self.himalaya(&["message", "read", "-m", &f, "--", &id], &[])) {
            Ok(v) => v,
            Err(d) => return d,
        };
        let all = fold(&body(&v));
        let head = &v["headers"];
        let mut r = vec![text("h", h), text("from", people(&head["from"])), text("to", people(&head["to"]))];
        for (k, w) in [("cc", "cc"), ("reply_to", "replyTo")] {
            let p = people(&head[w]);
            if !p.is_empty() && p != people(&head["from"]) {
                r.push(text(k, p));
            }
        }
        r.push(text("subject", head["subject"].as_str().unwrap_or("")));
        if let Some(d) = head["date"].as_str().and_then(|d| self.clock.local(d)) {
            r.push(text("date", self.clock.named(&d)));
        }
        let f = files(&v);
        if !f.is_empty() {
            r.push(text("attachments", f.join("; ")));
        }
        let data = (first(args) == 1).then(|| Data::Rows(vec![Ordered(r)]));
        let (shown, more, hint) = match (part(&all, args), arg(args, "match")) {
            (Some((t, m)), _) => (t, m, all.is_empty().then_some("This mail has no text.")),
            (None, Some(m)) => match near(&all, m) {
                Some((t, m)) => (t, m, Some("No line has exactly these words. These lines have some of them.")),
                None => return plain(err("not_found", Some("No line of the mail has any of these words. Read it without match."))),
            },
            (None, None) => (String::new(), None, None),
        };
        Done { shown: Outcome { data, text: Some(shown), more, hint: hint.map(str::to_string), ..blank(true) }, full: format!("{}\n\n{all}", v["headers"]), policy: "allow", wish: None, to_claude: None }
    }

    pub fn plan_email(&self, action: &str, args: &[(String, String)]) -> Result<Plan, Done> {
        let a = |k: &str| arg(args, k).unwrap_or("");
        if action == "email.create" {
            let to = receivers(a("to"))?;
            let subject = a("subject").split_whitespace().collect::<Vec<_>>().join(" ");
            let mut rows = Vec::new();
            let mut thread = Vec::new();
            if let Some(h) = arg(args, "reply_to").filter(|h| !h.trim().is_empty()) {
                let (f, id) = self.mail_of(h.trim())?;
                let v = self.himalaya(&["message", "read", "-m", &f, "--", &id], &[])?;
                let fine = |s: &str| !s.is_empty() && s.len() < 250 && s.chars().all(|c| c.is_ascii_graphic() && c != '<' && c != '>');
                let ids = v["headers"]["references"].as_array().into_iter().flatten().filter_map(Value::as_str);
                thread = ids.chain(v["messageId"].as_str()).filter(|s| fine(s)).map(str::to_string).collect();
                thread.drain(..thread.len().saturating_sub(20));
                rows.push(row("Answers", visible(&format!("“{}” from {}", v["subject"].as_str().unwrap_or(""), people(&v["headers"]["from"])), false)));
            }
            let body = a("body").to_string();
            let made = self.himalaya(&["message", "compose", &format!("--to={to}"), &format!("--subject={subject}")], if body.is_empty() { b"\n" } else { body.as_bytes() })?;
            rows.splice(0..0, [row("From", visible(&person(&made["from"]), false)), row("To", visible(&to, false)), row("Subject", visible(&subject, false))]);
            rows.push(row("What happens", "It is saved in the drafts of your mail account. Nothing is sent. A signature from the mail settings is added."));
            let texts = vec![row("Text", body.clone())];
            let changed = format!("saved a draft to {to}; it is not sent");
            return Ok(Plan { op: Op::Mail(Mail::Draft { to: to.clone(), subject: subject.clone(), body, thread }), title: "Save an email draft".into(), rows, texts, seen: vec![], target: format!("“{subject}” to {to}"), changed, note: None });
        }
        let h = a("message").trim();
        let (folder, id) = self.mail_of(h)?;
        if folder != "drafts" {
            return Err(bad("Only a draft can be sent. Make one with email.create first."));
        }
        let v = self.himalaya(&["message", "read", "-m", "drafts", "--", &id], &[])?;
        let raw = self.raw("drafts", &id)?;
        let head = &v["headers"];
        if ["to", "cc", "bcc", "replyTo", "from", "sender"].iter().any(|k| head["invalid"][k].as_array().is_some_and(|l| !l.is_empty())) {
            return Err(bad("An address in this draft is not valid. Tell the user."));
        }
        if ["to", "cc", "bcc"].iter().all(|k| people(&head[k]).is_empty()) {
            return Err(bad("This draft has no receiver. Tell the user."));
        }
        let shown = body(&v);
        let web = v["html"].as_str().map(html::text).filter(|w| w.split_whitespace().ne(shown.split_whitespace()));
        if shown.chars().count() + web.as_ref().map_or(0, |w| w.chars().count()) > MAX_SENT {
            return Err(bad("This mail is too long to show it whole in the question, so it is not sent from here. The user can send it in the mail program. Tell the user."));
        }
        let mut rows = vec![row("From", visible(&people(&head["from"]), false))];
        for (k, f) in [("To", "to"), ("Copy to (cc)", "cc"), ("Hidden copy to (bcc)", "bcc"), ("Answers go to", "replyTo")] {
            if !people(&head[f]).is_empty() {
                rows.push(row(k, visible(&people(&head[f]), false)));
            }
        }
        let subject = head["subject"].as_str().unwrap_or("").to_string();
        rows.push(row("Subject", visible(&subject, false)));
        for f in files(&v) {
            rows.push(row("Attachment", visible(&f, false)));
        }
        rows.push(row("Undo", "Not possible. The mail leaves this computer."));
        let mut texts = vec![row("Text", shown)];
        if let Some(w) = web {
            texts.push(row("It also has a web page part, which many programs show instead", w));
        }
        let to = ["to", "cc", "bcc"].iter().map(|k| people(&head[k])).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
        Ok(Plan { op: Op::Mail(Mail::Send { id, raw }), title: "SEND an email".into(), rows, texts, seen: vec![], target: format!("“{subject}” to {to}"), changed: format!("sent the mail to {to}"), note: None })
    }

    /// Does what the user said yes to.
    pub fn mail_do(&self, m: &Mail, changed: &str) -> (Done, Option<Undo>) {
        let done = |data, hint: Option<&str>| plain(Outcome { changed: Some(changed.into()), data, hint: hint.map(str::to_string), ..blank(true) });
        match m {
            Mail::Draft { to, subject, body, thread } => {
                let Some(h) = self.mail.clone() else { return (plain(err("unavailable", None)), None) };
                let text = if body.is_empty() { b"\n" } else { body.as_bytes() };
                let mut raw = Vec::new();
                if let Some(last) = thread.last() {
                    raw.extend(format!("In-Reply-To: <{last}>\r\nReferences: {}\r\n", thread.iter().map(|i| format!("<{i}>")).collect::<Vec<_>>().join("\r\n ")).bytes());
                }
                match h.bytes(&["message", "compose", &format!("--to={to}"), &format!("--subject={subject}")], text, &self.cancel) {
                    Ok(b) => raw.extend(b),
                    Err(t) => return (trouble(t), None),
                }
                let v = match self.himalaya(&["message", "add", "-m", "drafts", "-f", "draft", "-f", "seen"], &raw) {
                    Ok(v) => v,
                    Err(d) => return (d, None),
                };
                let Some(id) = v["id"].as_str() else { return (done(None, Some("The mail server did not say where the draft is, so it cannot be undone or sent from here. Tell the user.")), None) };
                let e = serde_json::json!({"id": id, "subject": subject, "to": [{"email": to}]});
                let data = Data::Rows(vec![self.mail_row("drafts", &e)]);
                let undo = self.raw("drafts", id).ok().map(|b| Undo::Draft { id: id.into(), digest: digest(&b), subject: subject.clone() });
                (done(Some(data), None), undo)
            }
            Mail::Send { id, raw } => {
                let Some(h) = &self.mail else { return (plain(err("unavailable", None)), None) };
                // Once it has started, a stop would only leave open whether it was sent.
                let d = match h.json(&["message", "send"], &own_id(raw), &AtomicBool::new(false)) {
                    Ok(v) if v["sent"].as_bool() == Some(true) || v["queued"].as_bool() == Some(true) => {
                        let gone = self.himalaya(&["message", "delete", "-m", "drafts", "--", id], &[]).is_ok_and(|v| v["count"].as_u64() == Some(1));
                        done(None, (!gone).then_some("The mail was sent, but its draft is still there. Tell the user."))
                    }
                    Err(Trouble::Said { code, text }) => trouble(Trouble::Said { code, text }),
                    _ => plain(err("failed", Some("The server did not say whether the mail was sent. Do not send it again. Tell the user to look into the sent mail."))),
                };
                (d, None)
            }
        }
    }

    /// The draft of an earlier change, if it is still as it was.
    pub fn same_draft(&self, id: &str, was: &str) -> Result<(), Done> {
        match self.raw("drafts", id) {
            Ok(b) if digest(&b) == was => Ok(()),
            Ok(_) => Err(plain(err("conflict", Some("The draft was changed after that, so it is not removed. Tell the user.")))),
            Err(_) => Err(plain(err("not_found", Some("The draft is no longer there. It may have been sent or deleted. Tell the user.")))),
        }
    }

    pub fn drop_draft(&self, id: &str) -> Result<(), String> {
        let v = self.himalaya(&["message", "delete", "-m", "drafts", "--", id], &[]).map_err(|d| d.shown.hint.unwrap_or_default())?;
        if v["count"].as_u64() == Some(1) { Ok(()) } else { Err("the draft was not found".into()) }
    }
}

/// The mail with another Message-ID than its draft. Gmail keeps one mail for each ID: the sent copy
/// would be the draft, and go to the trash with it (seen 2026-12-25).
fn own_id(raw: &[u8]) -> Vec<u8> {
    let mut at = 0;
    for line in raw.split_inclusive(|b| *b == b'\n') {
        if line.trim_ascii().is_empty() {
            break;
        }
        if line.get(..11).is_some_and(|n| n.eq_ignore_ascii_case(b"message-id:")) {
            // The ID may stand on the next line.
            if let Some(i) = raw[at..].iter().position(|b| *b == b'<') {
                let i = at + i + 1;
                return [&raw[..i], b"sent.", &raw[i..]].concat();
            }
        }
        at += line.len();
    }
    raw.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_mail_is_not_its_draft() {
        let t = |a: &str| String::from_utf8(own_id(a.as_bytes())).unwrap();
        assert_eq!(t("To: <a@x>\r\nMessage-ID: <1@x>\r\nReferences: <0@x>\r\n\r\nMessage-ID: <2@x>"), "To: <a@x>\r\nMessage-ID: <sent.1@x>\r\nReferences: <0@x>\r\n\r\nMessage-ID: <2@x>");
        assert_eq!(t("message-id:\n <1@x>\n\nb"), "message-id:\n <sent.1@x>\n\nb");
        for same in ["To: <a@x>\r\n\r\nMessage-ID: <2@x>", "", "X"] {
            assert_eq!(t(same), same);
        }
    }

    #[test]
    fn search_words_are_never_orders() {
        assert_eq!(quoted("from:anna is:unread -x or not \"a b\" date:2026 ~t {x} *"), ["\"anna\"", "\"is:unread\"", "\"-x\"", "\"or\"", "\"not\"", "\"a\"", "\"b\"", "\"date:2026\"", "\"~t\"", "\"{x}\""]);
        assert_eq!(starts(&quoted("meet anna")).unwrap(), ["meet*", "anna*"]);
        assert!(starts(&quoted("is:unread")).is_none() && starts(&quoted("or")).is_none());
    }

    #[test]
    fn receivers_are_addresses() {
        assert_eq!(receivers("anna@example.org").ok().unwrap(), "anna@example.org");
        assert_eq!(receivers("\"Anna T\" <anna@example.org>; b@x.co").ok().unwrap(), "Anna T <anna@example.org>, b@x.co");
        for b in ["", "Anna", "anna@", "a@b", "a@b.c\nBcc: x@y.z", "x <a@b.c> <d@e.f>", "a b@c.de", "@c.de", "a@.de", "a@b.c <x@y.z", "ä@b.de"] {
            assert!(receivers(b).is_err(), "{b}");
        }
    }
}
