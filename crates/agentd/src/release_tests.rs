//! Private results of a request of Claude (D91). Scripts stand in for Claude and for the question window.
//! Every prompt that Claude got is kept, and is read here: nothing of the files without a yes.

use std::fs;

use super::ask_tests::{World, world_in};
use super::*;
use crate::browser_tests::{stand_in, web};

/// What stands only in files, in their names, and in the name of a folder.
const SECRETS: [&str; 9] = ["Zanzibar", "Quillfeather", "zanzibar", "4711", "mira@", "Brontosaur", "Velociraptor", "Ichthyo", "Pterodactyl"];
const REPLY: &str = r#"{"action":"reply","args":{"text":"Done."}}"#;

fn call(action: &str, args: &[(&str, &str)]) -> String {
    let args: Vec<(String, String)> = args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    format!("{{\"action\":{},\"args\":{}}}", json_str(action), args_json(&args))
}

/// A request of Claude with these calls. `says` are the answers of the user, window by window.
fn go(calls: &[String], says: &[&str], office: bool) -> World {
    let mut web = web();
    let h = web.h.0.clone();
    fs::write(h.join("Documents/Zanzibar-offer.md"), "Dear Quillfeather,\nthe price is 4711 euros, write to mira@example.org.\nTwin line\nTwin line\n").unwrap();
    fs::write(h.join("Documents/plain.md"), "Brontosaur one\n").unwrap();
    fs::create_dir_all(h.join("Work/Velociraptor")).unwrap();
    fs::write(h.join("Work/Velociraptor/w.md"), "Pterodactyl\n").unwrap();
    if office {
        web.a.office = crate::convert_tests::office();
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).chain([REPLY]).collect();
    web.a.guard.allow_changes(&[h.join("Documents")]).unwrap();
    let mut w = world_in(web, "max_steps: 40", &calls);
    for (i, s) in says.iter().enumerate() {
        fs::write(h.join(format!("say.{}", i + 1)), format!("{s}\n")).unwrap();
    }
    w.push("Do something with my offer");
    w.finish();
    assert_eq!(w.one("select end_kind || ': ' || answer from requests"), "reply: Done.", "{}", w.one("select error from requests"));
    w
}

impl World {
    pub fn prompts(&self) -> Vec<String> {
        (1..).map(|n| self.file(&format!("prompt.{n}"))).take_while(|p| !p.is_empty()).collect()
    }
    fn asked(&self) -> usize {
        self.file("windows").lines().count()
    }
    /// In none of the prompts: nothing of the files, and not where the home folder is.
    fn clean(&self, but: &[&str]) {
        let home = self.web.h.0.canonicalize().unwrap().display().to_string();
        for (i, p) in self.prompts().iter().enumerate() {
            for s in SECRETS.into_iter().filter(|s| !but.contains(s)).chain([home.as_str()]) {
                assert!(!p.contains(s), "prompt {} holds {s}:\n{p}", i + 1);
            }
        }
    }
}

#[test]
fn nothing_goes_to_claude_without_a_yes() {
    let calls = [
        // Searches and readings, also of handles that it only guesses.
        call("files.find", &[("query", "*")]),
        call("files.find", &[("query", "offer")]),
        call("files.get", &[("file", "f3")]),
        call("files.get", &[("file", "f4")]),
        call("files.read", &[("file", "f3")]),
        call("files.read", &[("file", "f4")]),
        call("files.read", &[("file", "f5")]),
        call("files.read", &[("file", "f6")]),
        call("files.read", &[("file", "~/Documents/plain.md")]),
        // A folder that is not allowed: a no to it, and then no more questions for one.
        call("files.find", &[("query", "*"), ("folder", "~/Work")]),
        call("files.find", &[("query", "*"), ("folder", "~/Work"), ("limit", "3")]),
        call("files.read", &[("file", "f3"), ("start", "3")]),
        // Errors: missing, twice there, wrong kind, in the way, closed.
        call("files.read", &[("file", "~/Documents/none.md")]),
        call("files.edit", &[("file", "f3"), ("find", "Twin line"), ("replace", "x")]),
        call("files.edit", &[("file", "f4"), ("find", "Twin line"), ("replace", "x")]),
        call("docs.write", &[("file", "f3"), ("text", "x")]),
        call("sheets.get", &[("file", "f4")]),
        call("files.create", &[("path", "~/Documents/plain.md"), ("content", "x")]),
        call("files.read", &[("file", "~/.ssh/id_rsa")]),
        // Not in its list.
        call("files.delete", &[("file", "f1")]),
        call("undo.find", &[]),
        call("email.find", &[]),
        // Asked again after a no.
        call("files.read", &[("file", "~/Documents/plain.md"), ("limit", "50")]),
    ];
    let w = go(&calls, &[], false);
    w.clean(&[]);
    assert_eq!(w.prompts().len(), calls.len() + 1, "each call had its turn, and nothing is learned from a refused way");
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Step(_, _, "workflow", t) if t == REFUSED)));
    assert_eq!(w.one("select count(*) || '/' || ifnull(sum(sent), 0) from releases"), "5/0", "{}", w.one("select group_concat(source, ' | ') from releases"));
    // The same text again: the no still holds, and no window opens.
    assert_eq!(w.one("select count(*) || '' from releases where text like '%Brontosaur%'"), "1");
    // The user's own history has everything.
    assert!(w.one("select group_concat(result_full) from calls").contains("Quillfeather"));
}

#[test]
fn a_yes_sends_exactly_what_the_window_showed() {
    let read = |a: &[(&str, &str)]| call("files.read", a);
    let calls = [
        read(&[("file", "~/Documents/plain.md")]),
        read(&[("file", "~/Documents/Zanzibar-offer.md"), ("limit", "1")]),
        read(&[("file", "~/Documents/Zanzibar-offer.md"), ("start", "3")]),
        // The same text once more.
        read(&[("file", "~/Documents/plain.md"), ("limit", "50")]),
        // A change: its own yes, and nothing is told of it but that it was made.
        call("files.edit", &[("file", "~/Documents/plain.md"), ("find", "one"), ("replace", "two")]),
        call("files.copy", &[("source", "~/Documents/plain.md"), ("dest", "~/Documents/copy.md")]),
        // Now it is another text, so it is asked about again.
        read(&[("file", "~/Documents/plain.md")]),
    ];
    let w = go(&calls, &["allow", "deny", "allow", "allow", "allow", "deny"], false);
    w.clean(&["Brontosaur", "Zanzibar"]);
    let p = w.prompts();
    let last = p.last().unwrap();
    assert!(p[1].contains("Brontosaur one") && !last.contains("Brontosaur two"), "{last}");
    assert!(p[3].contains("Twin line") && !p[3].contains("Quillfeather"));
    assert_eq!(w.asked(), 6, "one window for each text and for each change");
    assert_eq!(w.one("select group_concat(sent, '') from (select sent from releases order by id)"), "1010");
    let q = w.file("question.1");
    assert!(q.starts_with("S\t") && q.contains("\nQ\tSend this text?") && q.contains("\nY\tSend\nN\tDo not send\nT\tSend this to Anthropic?\n"), "{q}");
    assert!(q.contains("V\t~/Documents/plain.md\n") && q.contains("B\tBrontosaur one"), "{q}");
    assert!(w.file("question.3").contains("K\tPart\nV\tstart: 3\n"));
    // What was sent is what the record says was sent.
    let sent = w.one("select text from releases where id = 1");
    assert!(p[1].contains(&sent) && !p[0].contains(&sent));
    // The changes were made, and Claude hears only `ok`.
    assert_eq!(fs::read_to_string(w.web.h.0.join("Documents/copy.md")).unwrap(), "Brontosaur two\n");
    assert!(p[5].contains("<result>{\"ok\":true}</result>") && !last.contains("\"undo\"") && !last.contains("\"changed\""), "{last}");
}

#[test]
fn allow_all_holds_for_one_request() {
    let read = call("files.read", &[("file", "~/Documents/plain.md")]);
    let calls = [
        read.clone(),
        call("files.edit", &[("file", "~/Documents/plain.md"), ("find", "one"), ("replace", "two")]),
        read.clone(),
        call("files.copy", &[("source", "~/Documents/plain.md"), ("dest", "~/Documents/copy.md")]),
        // A folder stays allowed after the request, so it is asked for all the same.
        call("files.read", &[("file", "~/Work/Velociraptor/w.md")]),
    ];
    let mut w = go(&calls, &["all", "deny", "deny"], false);
    assert_eq!(w.asked(), 2, "the first text and the folder");
    let q = w.file("question.1");
    assert!(q.contains("\nA\t“Allow all” holds until this request ends."), "{q}");
    assert!(w.file("question.2").contains("\nQ\tAllow this folder?") && !w.file("question.2").contains("\nA\t"));
    let p = w.prompts();
    assert!(p[3].contains("Brontosaur two") && !p.last().unwrap().contains("Pterodactyl"));
    assert_eq!(fs::read_to_string(w.web.h.0.join("Documents/copy.md")).unwrap(), "Brontosaur two\n");
    // Each step is in the record, with why it did not ask.
    assert_eq!(w.one("select count(*) || '' from events where kind = 'all allowed'"), "1");
    assert_eq!(w.one("select count(*) || '' from events where kind = 'not asked: all allowed'"), "3");
    assert_eq!(w.one("select count(*) || '' from calls where policy = 'ask: not again, all is allowed'"), "2");
    assert_eq!(w.one("select group_concat(sent, '') from releases"), "11");
    // The next request starts without it.
    let mut job = job_of(&mut w);
    job.claude = true;
    assert!(!w.agent.fresh(job, "agentos".into(), vec![]).all.load(Ordering::Relaxed));
}

#[test]
fn without_a_window_nothing_is_sent() {
    let web = web();
    let h = web.h.0.clone();
    fs::write(h.join("Documents/plain.md"), "Brontosaur one\n").unwrap();
    let read = call("files.read", &[("file", "~/Documents/plain.md")]);
    let mut w = world_in(web, "", &[&read, REPLY]);
    fs::remove_file(h.join("window")).unwrap();
    w.push("x");
    w.finish();
    w.clean(&[]);
    assert_eq!((w.one("select end_kind from requests"), w.one("select kind from events where kind like 'release%'")), ("reply".into(), "release not asked".into()));
    // A result that came without a word about Claude does not go there either.
    let mut job = job_of(&mut w);
    job.claude = true;
    let mut r = w.agent.fresh(job, "agentos".into(), vec![]);
    let turn = guard(&w.hub.record).turn(1, 90, "{}").unwrap();
    let id = guard(&w.hub.record).call(turn, "files.read", "{}", "{}").unwrap();
    let c = parse::Call { action: "files.read".into(), args: vec![] };
    let out = Outcome { text: Some("Brontosaur".into()), ..claude::made("", &err("", None)) };
    w.agent.settle(&mut r, Change { call: c, id, tokens: 0, news: channel().1 }, plain(out)).ok().unwrap();
    assert!(r.conv.last().unwrap().text.contains("denied") && r.private.is_empty());
}

fn job_of(w: &mut World) -> Job {
    let mut q = guard(&w.hub.queue);
    q.push(1, ":1", "x", true);
    q.next().unwrap()
}

#[test]
fn a_sheet_is_shown_first_too() {
    if crate::convert_tests::office().is_none() {
        return;
    }
    let calls = [
        call("docs.create", &[("path", "~/Documents/t.md"), ("text", "# Hello\n\nA text of Claude.")]),
        call("docs.export", &[("file", "~/Documents/t.md"), ("format", "docx"), ("dest", "~/Documents/t.docx")]),
        call("docs.edit", &[("file", "~/Documents/t.docx"), ("find", "Hello"), ("replace", "Good day")]),
        call("docs.edit", &[("file", "~/Documents/t.docx"), ("find", "Ichthy"), ("replace", "x")]),
        call("files.read", &[("file", "~/Documents/t.docx")]),
        call("docs.export", &[("file", "~/Documents/t.docx"), ("format", "pdf"), ("dest", "~/Documents/t.pdf")]),
        call("sheets.get", &[("file", "~/Documents/t.docx")]),
    ];
    let w = go(&calls, &["allow", "allow", "allow", "deny", "allow"], true);
    w.clean(&[]);
    let last = w.prompts().pop().unwrap();
    assert_eq!(last.matches("<result>{\"ok\":true}</result>").count(), 4, "{last}");
    assert!(w.web.h.0.join("Documents/t.pdf").exists() && w.asked() == 5);
}

#[test]
fn a_workflow_repeats_nothing_private() {
    let lesson = |note: &str| format!(r#"{{"name":"offer","title":"Offers","when":"offers","steps":[{{"action":"files.read","args":{{"file":"<path>"}},"note":"{note}"}}],"inputs":[{{"name":"path","about":"the file"}}]}}"#);
    let read = call("files.read", &[("file", "~/Documents/Zanzibar-offer.md")]);
    let try_it = |first: &str, second: &str| {
        let web = web();
        fs::write(web.h.0.join("Documents/Zanzibar-offer.md"), "Dear Quillfeather,\nthe price is 4711 euros, write to mira@example.org.\n").unwrap();
        fs::write(web.h.0.join("say"), "allow\n").unwrap();
        let mut w = world_in(web, "", &[&read, REPLY, &lesson(first), &lesson(second)]);
        w.push("Shorten the offer");
        w.finish();
        let t = Instant::now();
        while w.one("select count(*) || '' from events where kind = 'workflow'") == "0" && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        (w.one("select detail from events where kind = 'workflow'"), w.file("prompt.4"))
    };
    for bad in ["the price is 4,711", "like mira@example.org", "then: Euros; write to Mira", "see Zanzibar-offer.md"] {
        let (said, again) = try_it(bad, "read the price");
        // The name of the file is in the call of Claude, not in the result.
        if bad.contains("Zanzibar") {
            assert!(said.starts_with("Saved") && again.is_empty());
            continue;
        }
        assert!(said.starts_with("Saved the workflow") && again.contains("from a private result"), "{bad}: {said}");
    }
    let (said, _) = try_it("4711", "4711");
    assert!(said.starts_with("No workflow was saved: it repeats"), "{said}");
}

/// Stands only in the test mails.
const IN_MAILS: [&str; 10] = ["Anna", "anna@", "Invoice", "30 EUR", "inv.pdf", "shop@", "J\u{f6}rg", "evil@", "Monday", "ghost@"];

fn with_mail(calls: &[String], says: &[&str]) -> Option<(World, crate::pim_tests::World)> {
    let mails = crate::pim_tests::mail()?;
    let mut web = web();
    web.a.mail = mails.a.mail.clone();
    for (i, s) in says.iter().enumerate() {
        fs::write(web.h.0.join(format!("say.{}", i + 1)), format!("{s}\n")).unwrap();
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).chain([REPLY]).collect();
    let mut w = world_in(web, "max_steps: 40", &calls);
    w.push("Do something with my mail");
    w.finish();
    assert_eq!(w.one("select end_kind from requests"), "reply", "{}", w.one("select error from requests"));
    Some((w, mails))
}

#[test]
fn no_mail_goes_to_claude_without_a_yes() {
    let calls = [
        call("email.find", &[]),
        call("email.find", &[("query", "meeting"), ("folder", "all")]),
        call("email.get", &[("message", "m1")]),
        call("email.get", &[("message", "m2"), ("match", "pay")]),
        call("email.get", &[("message", "m99")]),
        call("email.find", &[("query", "zebra")]),
        call("email.create", &[("to", "nobody"), ("subject", "x"), ("body", "x")]),
        // Its own mail: made, and only the handle comes back.
        call("email.create", &[("to", "boss@example.net"), ("subject", "Hello"), ("body", "Good day"), ("reply_to", "m1")]),
        call("email.send", &[("message", "m1")]),
        // This account has no server to send with.
        call("email.send", &[("message", "m5")]),
        call("email.create", &[("to", "boss@example.net"), ("subject", "Two"), ("body", "x"), ("reply_to", "m2")]),
    ];
    let Some((w, _mails)) = with_mail(&calls, &["deny", "deny", "deny", "deny", "allow", "allow", "deny"]) else { return };
    let p = w.prompts();
    for (i, p) in p.iter().enumerate() {
        for s in IN_MAILS {
            assert!(!p.contains(s), "prompt {} holds {s}:\n{p}", i + 1);
        }
    }
    let last = p.last().unwrap();
    assert!(last.contains("<result>{\"ok\":true,\"data\":[{\"handle\":\"m5\"}]}</result>"), "{last}");
    assert_eq!(last.matches("not sure that the mail was sent. Do not send it again").count(), 1, "{last}");
    assert_eq!(w.one("select group_concat(source, ' | ') from (select source from releases order by id)"), "the list of your mail (inbox) | the search for \u{201c}meeting\u{201d} in your mail (all) | your mail \u{201c}Meeting on Monday\u{201d} | your mail \u{201c}Invoice 42\u{201d}");
    assert_eq!(w.one("select group_concat(state) from (select state from changes order by id)"), "done,failed,denied", "each has its own window");
    assert_eq!(w.asked(), 7);
}

#[test]
fn a_mail_is_sent_to_claude_as_shown() {
    let calls = [call("email.find", &[("query", "invoice")]), call("email.get", &[("message", "m1")])];
    let Some((w, _mails)) = with_mail(&calls, &["deny", "allow"]) else { return };
    let last = w.prompts().pop().unwrap();
    assert!(last.contains("Please pay 30 EUR.") && !last.contains("Anna"), "{last}");
    let q = w.file("question.2");
    for part in ["shop@example.com", "Invoice 42", "inv.pdf", "Please pay 30 EUR."] {
        assert!(q.contains(part), "{part}: {q}");
    }
}

/// Stands only in the test calendar.
const IN_CALENDAR: [&str; 8] = ["In UTC", "In Berlin", "Room 1", "Anna", "Whole day", "Over midnight", "Early bird", "Strange zone"];

fn with_calendar(calls: &[String], says: &[&str]) -> Option<(World, crate::pim_tests::World)> {
    let cal = crate::pim_tests::calendar()?;
    let mut web = web();
    web.a.calendar = cal.a.calendar.clone();
    for (i, s) in says.iter().enumerate() {
        fs::write(web.h.0.join(format!("say.{}", i + 1)), format!("{s}\n")).unwrap();
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).chain([REPLY]).collect();
    let mut w = world_in(web, "max_steps: 40", &calls);
    w.push("Do something with my calendar");
    w.finish();
    assert_eq!(w.one("select end_kind from requests"), "reply", "{}", w.one("select error from requests"));
    Some((w, cal))
}

#[test]
fn nothing_of_the_calendar_goes_to_claude_without_a_yes() {
    let find = |v: &[(&str, &str)]| call("calendar.find", v);
    let calls = [
        find(&[("since", "2026-12-28"), ("until", "2027-01-05")]),
        find(&[("since", "2026-12-28"), ("query", "berlin")]),
        find(&[("since", "2026-12-28"), ("query", "zebra")]),
        find(&[("since", "tomorrow")]),
        // At the time of "In UTC": only the user hears of that, and says yes to the first and no to the second.
        call("calendar.create", &[("title", "Trip"), ("start", "2026-12-28 00:00"), ("end", "2026-12-29 00:00")]),
        call("calendar.create", &[("title", "Call"), ("start", "2026-12-28 00:00"), ("end", "2026-12-28 23:59")]),
        call("calendar.create", &[("title", "Lunch"), ("start", "2026-12-28 12:00"), ("attendees", "x@example.org")]),
        call("calendar.create", &[("title", "Lunch"), ("start", "at noon")]),
        // Closed to Claude.
        call("calendar.delete", &[("event", "v1")]),
        call("claude.find", &[]),
    ];
    let Some((w, cal)) = with_calendar(&calls, &["deny", "deny", "deny", "allow", "deny"]) else { return };
    let p = w.prompts();
    for (i, p) in p.iter().enumerate() {
        for s in IN_CALENDAR {
            assert!(!p.contains(s), "prompt {} holds {s}:\n{p}", i + 1);
        }
    }
    let last = p.last().unwrap();
    assert!(!last.contains("\"error\":\"conflict\""), "that something is there is private too: {last}");
    assert_eq!(last.matches("<result>{\"ok\":true}</result>").count(), 1, "of the event only that it was added: {last}");
    assert_eq!(w.one("select group_concat(source, ' | ') from (select source from releases order by id)"), "your calendar | the search for \u{201c}berlin\u{201d} in your calendar | the search for \u{201c}zebra\u{201d} in your calendar");
    assert!(!last.contains("not_found"), "that nothing is there is private too: {last}");
    assert_eq!(w.one("select group_concat(state) from (select state from changes order by id)"), "done,denied");
    assert_eq!(w.asked(), 5);
    let q = w.file("question.4");
    assert!(q.contains("At the same time") && q.contains("In UTC"), "the user sees it: {q}");
    let new = fs::read_dir(cal.h.0.join("Cal/personal")).unwrap().flatten().filter(|f| fs::read_to_string(f.path()).unwrap().contains("SUMMARY:Trip")).count();
    assert_eq!(new, 1);
}

#[test]
fn events_are_sent_to_claude_as_shown() {
    let calls = [call("calendar.find", &[("since", "2026-12-28"), ("until", "2026-12-28")]), call("calendar.find", &[("since", "2026-12-29"), ("until", "2026-12-29")]), call("calendar.find", &[("since", "2027-01-15"), ("until", "2027-01-15")]), call("calendar.find", &[("since", "2027-01-16"), ("until", "2027-01-16")])];
    let Some((w, _cal)) = with_calendar(&calls, &["allow", "deny", "allow", "deny"]) else { return };
    let last = w.prompts().pop().unwrap();
    assert!(last.contains("In Berlin") && last.contains("Room 1") && !last.contains("Whole day"), "{last}");
    // An empty day goes there after a yes, and the yes is good for that day only.
    assert!(last.contains("There is no event from 2027-01-15 to 2027-01-15.") && !last.contains("from 2027-01-16"), "{last}");
    assert!(w.file("question.3").contains("There is no event from 2027-01-15") && w.asked() == 4);
    let q = w.file("question.1");
    for part in ["your calendar", "since: 2026-12-28, until: 2026-12-28", "In Berlin", "Room 1", "Anna"] {
        assert!(q.contains(part), "{part}: {q}");
    }
}

/// Stands only in the page, the title and the address of the user's own browser.
const IN_PAGES: [&str; 6] = ["Quillfeather", "4711", "Inbox of", "/konto", "Zanzibar", "Pay bill"];
const TREE: &str = r#"{"refs":{"e1":{"role":"button","name":"NAME"},"e6":{"role":"textbox","name":"FIELD"}},"snapshot":"- main\n  - paragraph\n    - StaticText \"TEXT\"\n  - button \"NAME\" [ref=e1]\n  - textbox \"FIELD\" [ref=e6]"}"#;

fn with_pages(request: &str, calls: &[String], says: &[&str]) -> World {
    pages(request, calls, says, false)
}

/// As above, and the page of the user is known already (D102).
fn with_notes(request: &str, calls: &[String], says: &[&str]) -> World {
    pages(request, calls, says, true)
}

fn pages(request: &str, calls: &[String], says: &[&str], known: bool) -> World {
    let mut web = web();
    let h = web.h.0.clone();
    let e = h.join("e");
    let second = stand_in(&e).second();
    let page = |at: &std::path::Path, text: &str, name: &str, field: &str| fs::write(at.join("page"), TREE.replace("TEXT", text).replace("NAME", name).replace("FIELD", field)).unwrap();
    page(&h, "Dear Quillfeather, you owe 4711 euros", "Pay bill", "Zanzibar code");
    page(&e, "The tower is 330 metres high", "More", "Word");
    fs::write(h.join("tabs"), r#"{"tabs":[{"tabId":"t2","targetId":"B","title":"Inbox of Quillfeather","url":"https://tea.example/konto/4711","active":true},{"tabId":"t3","targetId":"C","title":"Zanzibar","url":"https://bank.example/","active":false}]}"#).unwrap();
    fs::write(e.join("tabs"), r#"{"tabs":[{"tabId":"t1","targetId":"E","title":"","url":"about:blank","active":true}]}"#).unwrap();
    fs::write(e.join("next"), r#"{"tabs":[{"tabId":"t1","targetId":"E","title":"Tower","url":"https://wiki.example/tower","active":true}]}"#).unwrap();
    fs::write(e.join("results"), serde_json::json!({"result": r#"[{"title":"Tower","url":"https://wiki.example/tower","snippet":"high"}]"#}).to_string()).unwrap();
    web.a.empty = Some(Arc::new(std::sync::Mutex::new(second)));
    if known {
        let s = crate::sites::Store::new(h.join("data/workflows"));
        let mut b = web.a.browser.as_ref().unwrap().lock().unwrap();
        let never = std::sync::atomic::AtomicBool::new(false);
        b.open("https://tea.example/", &never).unwrap();
        let now = b.outline("B", &never).unwrap();
        drop(b);
        let t = |ok| crate::sites::Tried { label: "Zanzibar code", text: Some(if ok { "1" } else { "a" }), pick: false, ok };
        let mut trail = crate::sites::Trail::default();
        [false, true].iter().for_each(|ok| trail.filled(&s, "tea.example", &now, &[t(*ok)]).unwrap());
        web.a.sites = Some(Arc::new(s));
    }
    for (i, s) in says.iter().enumerate() {
        fs::write(h.join(format!("say.{}", i + 1)), format!("{s}\n")).unwrap();
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).chain([REPLY]).collect();
    let mut w = world_in(web, "max_steps: 40", &calls);
    // Tabs that are open already, one with an element that the local model saw.
    w.agent.actions.handle_for('b', "C");
    w.agent.actions.handle_for('e', "C\n1/1\nhttps://bank.example/\nbutton\nZanzibar");
    w.push(request);
    w.finish();
    assert_eq!(w.one("select end_kind from requests"), "reply", "{} {}", w.one("select error from requests"), w.one("select group_concat(action || ': ' || policy, char(10)) from calls"));
    w
}

fn no_page_in(w: &World) {
    for (i, p) in w.prompts().iter().enumerate() {
        for s in IN_PAGES {
            assert!(!p.contains(s), "prompt {} holds {s}:\n{p}", i + 1);
        }
    }
}

#[test]
fn a_page_of_the_user_needs_a_yes_for_each_text() {
    let get = |v: &[(&str, &str)]| call("tabs.get", v);
    let calls = [
        // Tabs from before, and an element there.
        get(&[("tab", "b1")]),
        call("page.click", &[("element", "e1")]),
        call("web.open", &[("url", "https://tea.example/")]),
        get(&[("tab", "b2")]),
        get(&[("tab", "b2"), ("what", "elements")]),
        get(&[("tab", "b2"), ("match", "euros")]),
        get(&[("tab", "b2"), ("match", "zebra")]),
        get(&[("tab", "b2"), ("what", "elements"), ("match", "zebra")]),
        // Guessed handles: the window asks, and tells Claude nothing.
        call("page.click", &[("element", "e2")]),
        call("page.type", &[("element", "e3"), ("text", "x")]),
        call("tabs.find", &[]),
    ];
    let w = with_pages("Look at https://tea.example/ for me", &calls, &["deny", "deny", "deny", "allow", "allow"]);
    no_page_in(&w);
    assert_eq!(w.one("select group_concat(policy, ' | ') from (select policy from calls order by id limit 3)"), "not run: a tab that Claude did not open | not run: a tab that Claude did not open | allow: the address is in the request");
    let p = w.prompts();
    // Of the opened page only the handle.
    assert!(p[3].contains("\"data\":[{\"handle\":\"b2\"}]"), "{}", p[3]);
    assert!(w.one("select group_concat(source) from releases").contains("the web page https://tea.example/konto/4711"));
    assert!(w.asked() >= 3);
    // With a yes it goes there, and only that text.
    let w = with_pages("Look at https://tea.example/ for me", &[call("web.open", &[("url", "https://tea.example/")]), get(&[("tab", "b2")])], &["allow"]);
    let p = w.prompts();
    assert!(!p[1].contains("4711") && p[2].contains("you owe 4711 euros"), "{}", p[2]);
    assert!(!w.web.h.0.join("e/calls").exists(), "the second browser was not needed");
}

#[test]
fn a_page_that_a_search_found_needs_no_yes_until_something_is_typed() {
    let get = |v: &[(&str, &str)]| call("tabs.get", v);
    let calls = [
        call("web.find", &[("query", "tower")]),
        call("web.open", &[("url", "https://wiki.example/tower")]),
        get(&[("tab", "b2")]),
        get(&[("tab", "b2"), ("what", "elements")]),
        call("page.click", &[("element", "e2")]),
        call("page.type", &[("element", "e3"), ("text", "hello")]),
        get(&[("tab", "b2"), ("match", "tower")]),
    ];
    let w = with_pages("How high is the tower?", &calls, &["allow", "allow", "allow", "deny"]);
    no_page_in(&w);
    let p = w.prompts();
    assert!(p[2].contains("https://wiki.example/tower") && p[3].contains("330 metres") && p[4].contains("\"Word\""), "{}", p[4]);
    assert_eq!(w.asked(), 4, "search, click, typing, and the text after it");
    assert!(p[7].ends_with("Your next call:") && p[7].matches("330 metres").count() == 1 && p[7].contains("\"error\":\"denied\""), "{}", p[7]);
    // The user's own browser was not used, and the second one is gone with all it had.
    assert!(!w.web.h.0.join("calls").exists());
    assert!(!w.web.h.0.join("e/browser-empty/profile").exists() && !w.agent.actions.empty.as_ref().unwrap().lock().unwrap().running());
}

#[test]
fn a_changed_address_opens_in_the_browser_of_the_user() {
    let calls = [call("web.find", &[("query", "tower")]), call("web.open", &[("url", "https://wiki.example/tower?a=1")]), call("tabs.get", &[("tab", "b2")])];
    let w = with_pages("How high is the tower?", &calls, &["allow", "allow", "deny"]);
    no_page_in(&w);
    assert_eq!(w.asked(), 3);
    assert!(w.file("calls").contains("wiki.example/tower?a=1") && !w.file("e/calls").contains("a=1"));
}

#[test]
fn next_may_be_pressed_on_each_page_of_a_form() {
    let get = |m: &str| call("tabs.get", &[("tab", "b2"), ("what", "elements"), ("match", m)]);
    let click = || call("page.click", &[("element", "e2")]);
    let calls = [
        call("web.open", &[("url", "https://tea.example/")]),
        get("bill"),
        click(),
        // The page was read since, so it may be the next page.
        get("bill"),
        click(),
        // Not read since: the same step again.
        click(),
    ];
    let w = with_pages("Look at https://tea.example/ for me", &calls, &["allow"; 8]);
    assert_eq!(w.one("select group_concat(policy, ' | ') from (select substr(policy, 1, 26) as policy from calls where action = 'page.click' order by id)"), "ask: yes | ask: yes | not run: repeated call");
}

#[test]
fn a_known_page_that_a_click_brings_needs_the_yes_too() {
    let click = [call("web.open", &[("url", "https://tea.example/")]), call("tabs.get", &[("tab", "b2"), ("what", "elements"), ("match", "bill")]), call("page.click", &[("element", "e2")])];
    let run = |says: &[&str]| {
        with_notes("Look at https://tea.example/ for me", &click, says)
    };
    // The open page is known, so it comes with the answer, and that text is asked about.
    let w = run(&["deny", "deny", "allow", "deny"]);
    no_page_in(&w);
    let p = w.prompts();
    assert!(p[1].contains("\"ok\":true") && p[1].contains("\"handle\":\"b") && !p[1].contains("\"handle\":\"e"), "the step itself is told: {}", p[1]);
    assert!(p[1].contains("did not send you the text") && !p[1].contains("in data") && !p[1].contains("digits"), "{}", p[1]);
    let w = run(&["allow", "allow", "allow", "allow"]);
    assert!(w.prompts()[1].contains("Zanzibar code") && w.prompts()[1].contains("This page is known"), "{}", w.prompts()[1]);
    assert!(w.file("question.1").contains("Zanzibar code"), "the window showed it");
}

#[test]
fn the_text_of_a_page_that_came_with_a_click_is_page_text() {
    let row = |l: &[(&str, &str)]| Ordered(l.iter().map(|(k, v)| (k.to_string(), Scalar::Text(v.to_string()))).collect());
    let o = |data, text: Option<&str>| Outcome { ok: true, data: Some(Data::Rows(vec![data])), text: text.map(String::from), hint: Some("its text came along".into()), ..claude::made("web.open", &err("", None)) };
    let tab = o(row(&[("h", "b1"), ("title", "Welcome, Mira")]), Some("Born 3 May"));
    for action in ["page.click", "page.fill", "web.open"] {
        assert!(claude::has_page(action, &tab));
        let m = claude::made(action, &tab);
        assert!(m.text.is_none() && m.hint.as_deref().is_some_and(|h| !h.contains("came along")));
        assert_eq!(format!("{:?}", m.data), format!("{:?}", Some(Data::Rows(vec![row(&[("h", "b1")])]))), "only the tab");
    }
    assert!(!claude::has_page("page.click", &o(row(&[("h", "b1")]), None)));
}

/// As the window does it with "Continue". `None` = it cannot go on.
fn go_on(w: &mut World, old: i64) -> Option<i64> {
    let b = guard(&w.hub.record).stopped(old).unwrap()?;
    let id = w.push(&b.text);
    guard(&w.hub.record).goes_on(id, old).unwrap();
    w.finish();
    Some(id)
}

#[test]
fn a_request_goes_on_where_it_broke_off() {
    let click = || call("page.click", &[("element", "e1")]);
    let read = || call("tabs.get", &[("tab", "b1"), ("what", "elements"), ("match", "bill")]);
    let calls = [
        call("web.open", &[("url", "https://tea.example/")]), read(), click(), call("ask", &[("question", "Which bill?")]),
        call("tabs.get", &[("tab", "b1"), ("what", "elements"), ("match", "code")]),
        // The limit of steps ends it here. The second one:
        read(), click(), REPLY.to_string(),
    ];
    let web = web();
    let h = web.h.0.clone();
    fs::write(h.join("page"), TREE.replace("TEXT", "Dear Quillfeather").replace("NAME", "Pay bill").replace("FIELD", "Zanzibar code")).unwrap();
    fs::write(h.join("tabs"), r#"{"tabs":[{"tabId":"t2","targetId":"B","title":"Inbox of Quillfeather","url":"https://tea.example/konto/4711","active":true}]}"#).unwrap();
    fs::write(h.join("say"), "allow\n").unwrap();
    // "Allow all" in the second one, before the button that was pressed already.
    let mut w = world_in(web, "max_steps: 40\nclaude_steps: 4", &calls.iter().map(String::as_str).collect::<Vec<_>>());
    let old = w.push("Look at https://tea.example/ for me");
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(w.hub.answer(old, vec![("The Zanzibar one".into(), false)]).unwrap());
    w.finish();
    assert_eq!(w.one("select end_kind from requests"), "stopped", "{}", w.one("select error from requests"));
    let b = guard(&w.hub.record).stopped(old).unwrap().unwrap();
    assert_eq!((b.pressed.clone(), b.url.as_str(), b.answers.len()), (vec!["button “Pay bill” on tea.example".to_string()], "https://tea.example/", 1), "{b:?}");
    let asked = w.asked();
    fs::write(w.web.h.0.join(format!("say.{}", asked + 1)), "all\n").unwrap();
    let first = w.prompts().len();
    let id = go_on(&mut w, old).unwrap();
    let p = &w.prompts()[first];
    assert!(p.contains("THIS REQUEST GOES ON") && p.contains("The user answered: The Zanzibar one") && p.contains("call ask") && p.contains("Look at https://tea.example/"), "{p}");
    assert!(!p.contains("Pay bill") && !p.contains("Quillfeather") && !p.contains("konto"), "no text of the page: {p}");
    // After "Allow all" the button that was pressed before still asks, and says why.
    let q = w.file(&format!("question.{}", w.asked()));
    assert!(q.contains("Click in a web page") && q.contains("pressed before this request broke off"), "{} windows: {q}", w.asked());
    assert_eq!(go_on(&mut w, old), None, "only once");
    assert!(guard(&w.hub.record).stopped(id).unwrap().is_none(), "it has an answer");
}
