//! A run that waits because it is stuck or paused, and how the user lets it go on (D112). Scripts stand in for
//! Claude, the browser and the question window, and a small server for the local model. All values are made up.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;

use super::ask_tests::{World, world};
use super::form_tests::{FORM, click, go};
use super::vault_tests::{call, fill, opened, reply};
use super::*;
use crate::aside::{MAX_HELD, PAUSED, STUCK};
use crate::editor;
use crate::sites::mark;
use crate::workflows::PageText;

/// In place of an answer: the model thinks until somebody stops it.
const THINKS: &str = "thinks";
/// This field is not on the page.
const WRONG: &str = "e99 = vault:city";

/// The local model gives these answers in their order, and keeps every prompt as `local.N`.
fn local(w: &mut World, calls: &[String]) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    w.agent.llama = Llama::for_tests(l.local_addr().unwrap());
    let (at, mut calls) = (w.web.h.0.clone(), calls.to_vec().into_iter());
    std::thread::spawn(move || {
        let (mut n, mut open) = (0, Vec::new());
        for s in l.incoming() {
            let (mut s, mut b, mut buf) = (s.unwrap(), Vec::new(), [0u8; 65536]);
            let whole = |b: &[u8]| {
                let t = String::from_utf8_lossy(b).into_owned();
                let (head, _) = t.split_once("\r\n\r\n")?;
                let long: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
                (b.len() >= head.len() + 4 + long).then(|| String::from_utf8_lossy(&b[head.len() + 4..]).into_owned())
            };
            let body = loop {
                match whole(&b) {
                    Some(t) => break t,
                    None => match s.read(&mut buf) {
                        Ok(n) if n > 0 => b.extend(&buf[..n]),
                        _ => break String::new(),
                    },
                }
            };
            let mut say = |t: &str| {
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{t}").as_bytes());
            };
            if !b.starts_with(b"POST") {
                say("");
                continue;
            }
            n += 1;
            fs::write(at.join(format!("local.{n}")), body).unwrap();
            let c = calls.next().unwrap_or_else(|| reply("No more answers."));
            if c == THINKS {
                say("data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Hm\"}}]}\n\n");
                open.push(s);
                continue;
            }
            let (_, rest) = c.split_once("\"action\":\"").unwrap();
            let (name, args) = rest.split_once("\",\"args\":").unwrap();
            say(&format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"function\":{{\"name\":\"{name}\",\"arguments\":{}}}}}]}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n", json_str(&args[..args.len() - 1])));
        }
    });
}

impl World {
    /// A request for the local model from the window.
    fn push_local(&mut self, text: &str) -> i64 {
        let id = guard(&self.hub.record).request(1, text, "agentos").unwrap();
        let mut q = guard(&self.hub.queue);
        q.seen(":1", "agentos");
        q.push(id, ":1", text, true);
        id
    }
    /// Goes on until it waits for the user or is over. The kind of the card, and its reason.
    fn waits(&mut self, id: i64) -> (String, String) {
        let t = Instant::now();
        loop {
            self.run();
            if let Some((_, c)) = self.hub.asks.list().into_iter().find(|a| a.0 == id) {
                return (c.kind, c.questions[0].1.first().cloned().unwrap_or_default());
            }
            let over = self.one(&format!("select end_kind from requests where id = {id}"));
            assert!(over.is_empty() && t.elapsed() < Duration::from_secs(20), "it does not wait: {} | {}", self.ended(), self.policies());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn fix(&self, id: i64, how: &str, text: &str) {
        assert!(self.hub.fix(id, how, text).unwrap(), "it does not wait: {}", self.ended());
    }
    fn local_prompts(&self) -> Vec<String> {
        (1..).map(|n| self.file(&format!("local.{n}"))).take_while(|p| !p.is_empty()).collect()
    }
    fn windows(&self) -> Vec<String> {
        (1..).map(|n| self.file(&format!("question.{n}"))).take_while(|p| !p.is_empty()).collect()
    }
    fn all_of(&self, id: i64) -> runs::Run {
        guard(&self.hub.record).whole_run(id).unwrap().unwrap()
    }
    /// Presses "Pause" as soon as this text is in the file.
    fn pause_at(&self, id: i64, file: &str, text: &'static str) -> std::thread::JoinHandle<()> {
        let (hub, f) = (self.hub.clone(), self.web.h.0.join(file));
        std::thread::spawn(move || {
            let t = Instant::now();
            while !fs::read_to_string(&f).is_ok_and(|t| t.contains(text)) && t.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
            guard(&hub.queue).pauser(id).expect("it runs").store(true, Ordering::Relaxed);
        })
    }
    /// The answers of the question window from this one on.
    fn says(&self, from: usize, l: &[&str]) {
        for n in from..from + 8 {
            let _ = fs::remove_file(self.web.h.0.join(format!("say.{n}")));
        }
        l.iter().enumerate().for_each(|(i, t)| fs::write(self.web.h.0.join(format!("say.{}", from + i)), format!("{t}\n")).unwrap());
    }
}

/// Opens the page and names a field that is not there, then gives up.
fn trouble() -> Vec<String> {
    let [a, b] = opened();
    vec![a, b, fill(WRONG), reply("I cannot fill the field.")]
}
fn look() -> String {
    call("tabs.get", &[("tab", "b1"), ("what", "elements")])
}
fn with(a: Vec<String>, b: &[String]) -> Vec<String> {
    a.into_iter().chain(b.iter().cloned()).collect()
}

#[test]
fn a_run_that_gave_up_goes_on_with_the_words_of_the_user() {
    let mut w = go(with(trouble(), &[look(), fill("e1 = vault:city"), reply("It is filled in.")]), "");
    let id = w.push(FORM);
    let (kind, why) = w.waits(id);
    assert_eq!(kind, STUCK, "{why}");
    {
        let q = guard(&w.hub.queue);
        assert!(q.knows(id) && q.running().is_none() && q.is_aside(id));
    }
    let run = w.all_of(id);
    assert!(run.kind.is_empty() && run.stuck.is_some(), "{run:?}");
    assert!(!w.hub.answer(id, vec![("x".into(), false)]).unwrap(), "it is no question");
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Asks(i, c) if i == id && c.kind == STUCK && c.questions[0].0.contains("I cannot"))));
    w.fix(id, "told", "Use the first field for the city.");
    assert!(!w.hub.fix(id, "told", "again").unwrap(), "only once");
    w.finish();
    assert_eq!(w.ended(), "reply: It is filled in.", "{}", w.policies());
    let p = &w.prompts()[4];
    assert!(p.contains("Use the first field for the city.") && p.contains(FORM) && p.contains("e99"), "the whole conversation is there: {p}");
    let run = w.all_of(id);
    assert!(run.stuck.is_none() && run.requests == [id], "{:?}", run.stuck);
    let c: Vec<_> = run.corrections.iter().filter(|c| c.kind == "told").collect();
    assert!(c.len() == 1 && c[0].said.contains("the first field") && c[0].mark == mark("Personal data") && c[0].n > 0 && !c[0].kept, "{c:?}");
    guard(&w.hub.record).remembered(id, c[0].n).unwrap();
    assert!(w.all_of(id).corrections.iter().any(|c| c.kept));
}

#[test]
fn a_secret_in_the_words_becomes_its_key() {
    let mut w = go(with(trouble(), &[reply("Done.")]), "");
    let id = w.push(FORM);
    w.waits(id);
    w.fix(id, "told", "The number is X123 4567.");
    w.finish();
    assert!(w.prompts()[4].contains("The number is vault:passport_number."), "{}", w.prompts()[4]);
    w.no_secret();
}

#[test]
fn new_steps_and_new_time_after_it_waited() {
    let [a, b] = opened();
    let mut w = go(vec![a, b, fill("e1 = vault:city"), reply("Done.")], "2");
    let id = w.push(FORM);
    assert_eq!(w.waits(id), (STUCK.into(), why::STEPS.into()));
    w.fix(id, "told", "Go on.");
    w.finish();
    assert_eq!(w.ended(), "reply: Done.", "{}", w.policies());
    // The time limit, while the local model thinks. Waiting is not part of it.
    let mut w = world("max_seconds: 1", &[]);
    local(&mut w, &[THINKS.into(), reply("Now I know.")]);
    let id = w.push_local("What is tea?");
    assert_eq!(w.waits(id), (STUCK.into(), why::TIME.into()));
    std::thread::sleep(Duration::from_millis(1100));
    w.fix(id, "told", "Answer in one word.");
    w.finish();
    assert_eq!(w.ended(), "reply: Now I know.");
}

#[test]
fn the_same_step_again_waits_too() {
    let [a, b] = opened();
    let mut w = go(vec![a, b, look(), look(), look(), look(), look(), look(), reply("Done.")], "");
    let id = w.push(FORM);
    assert_eq!(w.waits(id), (STUCK.into(), why::REPEATED.into()), "{}", w.policies());
    let n = w.prompts().len();
    fs::copy(w.web.h.0.join("answer.9"), w.web.h.0.join(format!("answer.{}", n + 1))).unwrap();
    w.fix(id, "told", "Look at it once more.");
    w.finish();
    assert!(w.ended().starts_with("reply"), "{}", w.ended());
}

#[test]
fn a_field_that_was_not_found_may_be_tried_again_after_a_look() {
    let [a, b] = opened();
    let mut w = go(vec![a, b, fill(WRONG), look(), fill(WRONG), fill(WRONG), reply("Done.")], "");
    let id = w.push(FORM);
    w.waits(id);
    // The one after the look is really tried, the one right after it is not.
    let l: Vec<String> = w.policies().split(" | ").filter(|p| p.starts_with("page.fill")).map(str::to_string).collect();
    assert_eq!((l.len(), l.iter().map(|p| p.contains("repeated call")).collect::<Vec<_>>()), (3, vec![false, false, true]), "{}", w.policies());
}

#[test]
fn a_form_that_was_begun_and_has_an_empty_required_field_is_not_done() {
    use agentos_core::types::{Data, Ordered, Outcome};
    let row = |h: &str, flags: &str| Ordered([("handle", h), ("flags", flags)].iter().map(|(k, v)| (k.to_string(), agentos_core::types::Scalar::Text(v.to_string()))).collect());
    let out = |ok: bool, rows: Vec<Ordered<agentos_core::types::Scalar>>| Outcome { ok, data: Some(Data::Rows(rows)), ..crate::actions::blank(true) };
    let did = |l: &mut HashMap<String, &'static str>, action: &str, args: &[(&str, &str)], o: Outcome| note_wrong(l, &parse::Call { action: action.into(), args: args.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }, &o);
    let mut l = HashMap::new();
    did(&mut l, "tabs.get", &[], out(true, vec![row("e1", "required, empty"), row("e2", "required"), row("e3", "empty"), row("e4", "required, not checked"), row("e5", "required, empty")]));
    assert_eq!(l.len(), 3);
    did(&mut l, "page.fill", &[("fields", "e1 = x")], out(false, vec![]));
    assert_eq!(l.len(), 3, "it did not work");
    did(&mut l, "page.fill", &[("fields", "e1 = x\ne4 = yes")], out(true, vec![]));
    assert_eq!(l.iter().collect::<Vec<_>>(), [(&"e5".to_string(), &why::EMPTY)]);
    did(&mut l, "page.click", &[("element", "e9")], out(true, vec![]));
    assert!(l.is_empty(), "another page");
    did(&mut l, "tabs.get", &[], out(true, vec![row("e1", "required, error: this is not accepted"), row("e2", "format: error page")]));
    assert_eq!(l.into_iter().collect::<Vec<_>>(), [("e1".to_string(), why::PAGE)]);
}

#[test]
fn it_is_not_done_while_the_page_does_not_lead_on() {
    let [a, b] = opened();
    let calls = |last: Vec<String>| with(vec![a.clone(), b.clone(), fill("e1 = vault:city"), click("e2")], &last);
    for (stays, last, stuck) in [(true, vec![reply("The page does not take it.")], true), (false, vec![reply("Next page.")], false), (true, vec![fill("e1 = Tamm"), reply("Filled in again.")], false)] {
        let mut w = go(calls(last), "");
        if stays {
            for n in 1..4 {
                fs::remove_file(w.web.h.0.join(format!("then.{n}"))).unwrap();
            }
        }
        let id = w.push(FORM);
        if stuck {
            assert_eq!(w.waits(id), (STUCK.into(), why::STAYED.into()), "{}", w.policies());
        }
        let named = |w: &World| w.all_of(id).stuck.is_some_and(|s| s.why == why::STAYED && s.page == "Personal data");
        assert!(!stuck || named(&w), "{:?}", w.all_of(id).stuck);
        w.finish();
        assert_eq!(named(&w), stuck, "nobody helped, so it is no good end");
        assert!(w.ended().starts_with("reply: "), "{}", w.ended());
        assert_eq!(w.one("select count(*) || '' from events where kind = 'waits for the owner'"), if stuck { "1" } else { "0" }, "{}", w.policies());
    }
}

#[test]
fn a_request_of_another_program_ends_as_before() {
    let mut w = go(trouble(), "");
    let id = guard(&w.hub.record).request(1, FORM, "agentos-ask").unwrap();
    {
        let mut q = guard(&w.hub.queue);
        q.seen(":3", "agentos-ask");
        q.push_claude(id, ":3", FORM, false);
    }
    // `run` of the tests says "agentos" for all.
    let t = Instant::now();
    while w.one("select end_kind from requests").is_empty() && t.elapsed() < Duration::from_secs(20) {
        let j = guard(&w.hub.queue).next();
        if let Some(j) = j {
            w.agent.handle(j, "agentos-ask".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(w.ended().starts_with("reply: I cannot") && w.hub.asks.list().is_empty(), "{}", w.ended());
}

#[test]
fn pause_drops_the_thought_and_go_on_thinks_again() {
    // Without web pages.
    let mut w = world("", &[]);
    local(&mut w, &[THINKS.into(), reply("Tea is a plant.")]);
    let id = w.push_local("What is tea?");
    assert!(guard(&w.hub.queue).pauser(id).is_none(), "in the queue there is nothing to pause");
    let p = w.pause_at(id, "local.1", "");
    assert_eq!(w.waits(id), (PAUSED.into(), why::PAUSED.into()));
    p.join().unwrap();
    assert!(guard(&w.hub.queue).pauser(id).is_none(), "it waits already");
    let run = w.all_of(id);
    assert!(run.stuck.is_none() && run.kind.is_empty(), "a pause is no trouble: {:?}", run.stuck);
    w.fix(id, "myself", "");
    w.finish();
    assert_eq!(w.ended(), "reply: Tea is a plant.");
    assert_eq!(w.local_prompts().len(), 2);
    assert!(w.all_of(id).steps.iter().all(|s| s.error.is_empty()));
}

#[test]
fn a_paused_run_can_be_stopped_also_with_a_page() {
    let [a, b] = opened();
    let mut w = go(vec![], "");
    local(&mut w, &[a, b, THINKS.into(), reply("never")]);
    let id = w.push_local(FORM);
    let p = w.pause_at(id, "local.3", "");
    assert_eq!(w.waits(id).0, PAUSED);
    p.join().unwrap();
    assert!(w.hub.stop_ask(id));
    w.run();
    assert_eq!(w.one("select end_kind from requests"), "cancelled");
    assert_eq!(w.local_prompts().len(), 3, "nothing began after it");
    assert!(!w.hub.fix(id, "told", "x").unwrap() && w.hub.asks.list().is_empty() && !guard(&w.hub.queue).knows(id));
}

#[test]
fn a_change_is_finished_before_the_pause() {
    let [a, b] = opened();
    let mut w = go(vec![a, b, fill("e1 = vault:city"), reply("Done.")], "");
    let id = w.push(FORM);
    // The click comes while the browser fills the field.
    let p = w.pause_at(id, "calls", "fill @e1");
    let kind = w.waits(id).0;
    p.join().unwrap();
    assert_eq!(kind, PAUSED);
    assert_eq!(w.one("select group_concat(state) from changes"), "done", "{}", w.policies());
    w.fix(id, "told", "Go on.");
    w.finish();
    assert_eq!(w.ended(), "reply: Done.");
}

#[test]
fn after_the_user_did_it_the_page_is_read_first() {
    // It tries the old handle before it reads the page again.
    let mut w = go(with(trouble(), &[fill("e1 = vault:city"), click("e2"), look(), fill("e1 = vault:city"), reply("Done.")]), "");
    let id = w.push(FORM);
    w.waits(id);
    w.fix(id, "myself", "");
    w.finish();
    assert_eq!(w.ended(), "reply: Done.", "{}", w.policies());
    assert!(w.prompts()[4].contains("The user did a part of this by hand") && w.prompts()[4].contains("tabs.get with tab="), "{}", w.prompts()[4]);
    assert!(w.prompts()[4].contains("The page can show its old error until its button is pressed"));
    assert_eq!(w.policies().matches(AGED).count(), 2, "{}", w.policies());
    assert_eq!(w.file("calls").matches("fill @e1 -- Riverton").count(), 1);
    assert!(!w.file("calls").contains("click @e2"));
    assert!(w.all_of(id).corrections.iter().any(|c| c.kind == "myself"));
}

/// On the last page of the form: the button that sends was pressed, then something broke.
fn sent(after: &[String]) -> (World, i64) {
    let [a, b] = opened();
    let calls = with(vec![a, b, fill("e1 = vault:city"), click("e2"), look(), fill("e4 = vault:passport_number"), click("e2"), look(), click("e5"), fill(WRONG), reply("I cannot tell.")], after);
    let mut w = go(calls, "");
    // The page after it still has the button.
    let last = w.file("then.2");
    fs::write(w.web.h.0.join("then.3"), last).unwrap();
    w.says(1, &["all", "allow", "allow", "allow", "allow"]);
    let id = w.push(FORM);
    assert_eq!(w.waits(id).0, STUCK, "{}", w.policies());
    assert!(w.file("calls").contains("click @e"), "{}", w.policies());
    (w, id)
}

#[test]
fn what_may_have_sent_something_is_not_pressed_again_without_a_question() {
    for how in ["told", "myself"] {
        let (mut w, id) = sent(&[look(), click("e5"), reply("Done.")]);
        let (asked, clicks) = (w.windows().len(), w.file("calls").matches("click @").count());
        w.says(asked + 1, &["deny", "deny"]);
        w.fix(id, how, if how == "told" { "Press the button again, you need not ask me." } else { "" });
        w.finish();
        let q = w.windows();
        assert!(q.len() == asked + 1 && q[asked].contains("pressed before in this request") && !q[asked].contains("Allow all"), "{how}: {} {:?}", w.policies(), q.last());
        assert_eq!(w.file("calls").matches("click @").count(), clicks, "{how}");
    }
}

/// The local model is stuck on the first page, and the user chose "Let Claude do this part".
fn lent(claude: &[String], says: &[&str], then: &[String]) -> (World, i64) {
    let mut w = go(claude.to_vec(), "");
    local(&mut w, &with(trouble(), then));
    let id = w.push_local(FORM);
    assert_eq!(w.waits(id).0, STUCK, "{}", w.policies());
    let n = w.windows().len();
    w.says(n + 1, says);
    w.fix(id, "claude", "");
    (w, id)
}

#[test]
fn claude_does_one_page_and_the_local_model_goes_on() {
    let (mut w, id) = lent(&[look(), fill("e1 = vault:city"), click("e2"), reply("never asked")], &["allow", "allow", "allow", "allow"], &[look(), reply("Claude did the first page.")]);
    w.finish();
    assert_eq!(w.ended(), "reply: Claude did the first page.", "{} {:?}", w.policies(), w.windows());
    let p = w.prompts();
    assert_eq!(p.len(), 3, "its part ends with the page: {}", w.policies());
    assert!(p[0].contains(FORM) && p[0].contains("DONE SO FAR") && p[0].contains("Do ONLY this page"), "{}", p[0]);
    // The next page is not for Claude, and nobody was asked about it.
    assert!(p.iter().all(|p| !p.contains("Papers of")) && w.windows().iter().all(|q| !q.contains("Papers of")));
    let l = w.local_prompts();
    assert!(l[4].contains("Another assistant did a part of this") && l[4].contains(FORM), "{}", l[4]);
    let run = w.all_of(id);
    assert!(run.stuck.is_none() && run.corrections.iter().any(|c| c.kind == "claude"), "{:?}", run.corrections);
    assert_eq!(w.one("select count(*) || '' from events where kind = 'workflow' and detail like '%saved%'"), "0", "no workflow of half a way");
    w.no_secret();
}

#[test]
fn claude_gets_the_steps_and_the_page_only_after_a_yes_to_each() {
    let (mut w, _) = lent(&[look(), reply("I see nothing.")], &["deny", "deny", "deny"], &[look(), reply("Done.")]);
    w.finish();
    let (p, q) = (w.prompts(), w.windows());
    assert!(q.iter().any(|q| q.contains("what this request did so far")), "{q:?}");
    assert!(q.iter().filter(|q| q.contains("Anthropic")).count() >= 2, "one for the steps, one for the page: {q:?}");
    for t in &p {
        assert!(t.contains(FORM) && !t.contains("DONE SO FAR") && !t.contains("Personal data") && !t.contains("Quillfeather") && !t.contains("vault:last_name"), "{t}");
    }
    assert!(w.ended().starts_with("reply"), "{}", w.ended());
}

#[test]
fn allow_all_is_not_carried_over_to_claude() {
    let [a, b] = opened();
    let mut w = go(vec![look(), fill("e1 = vault:city"), reply("Done here.")], "");
    // "Allow all" for the local model.
    local(&mut w, &[a, b, fill("e1 = vault:city"), fill(WRONG), reply("I cannot."), look(), reply("Done.")]);
    w.says(1, &["all"]);
    let id = w.push_local(FORM);
    w.waits(id);
    let n = w.windows().len();
    w.says(n + 1, &["allow", "allow", "deny"]);
    w.fix(id, "claude", "");
    w.finish();
    let q = w.windows();
    assert_eq!(q.len(), n + 3, "the steps, the page and the change: {} {q:?}", w.policies());
    assert_eq!(w.file("calls").matches("fill @e1 -- Riverton").count(), 1, "only the one of the local model");
}

#[test]
fn claude_does_not_press_again_what_may_have_sent() {
    let [a, b] = opened();
    let mut w = go(vec![look(), click("e5"), reply("Stopped.")], "");
    local(&mut w, &[a, b, fill("e1 = vault:city"), click("e2"), look(), fill("e4 = vault:passport_number"), click("e2"), look(), click("e5"), fill(WRONG), reply("I cannot tell."), look(), reply("Done.")]);
    let last = w.file("then.2");
    fs::write(w.web.h.0.join("then.3"), last).unwrap();
    w.says(1, &["all", "allow", "allow", "allow", "allow"]);
    let id = w.push_local(FORM);
    w.waits(id);
    let (n, clicks) = (w.windows().len(), w.file("calls").matches("click @").count());
    // "Allow all" at the steps so far.
    w.says(n + 1, &["all", "deny", "deny"]);
    w.fix(id, "claude", "");
    w.finish();
    let q = w.windows();
    assert!(q[n..].iter().any(|q| q.contains("pressed before in this request")), "{} {:?}", w.policies(), &q[n..]);
    assert_eq!(w.file("calls").matches("click @").count(), clicks, "{}", w.policies());
}

#[test]
fn claude_does_the_rest_when_there_is_no_page() {
    let mut w = world("max_seconds: 1", &[&reply("Tea is a plant.")]);
    local(&mut w, &[THINKS.into()]);
    let id = w.push_local("What is tea?");
    w.waits(id);
    w.fix(id, "claude", "");
    w.finish();
    assert_eq!(w.ended(), "reply: Tea is a plant.", "{:?}", w.windows());
    assert!(w.local_prompts().len() == 1 && w.prompts().len() == 1);
}

#[test]
fn a_no_to_the_page_leaves_claude_without_it_and_stop_works() {
    let (mut w, id) = lent(&[look()], &[], &[]);
    // The question about the steps is on its way; the run is stopped meanwhile.
    let s = guard(&w.hub.queue).stopper(id);
    s.expect("it can be stopped").store(true, Ordering::Relaxed);
    w.finish();
    assert_eq!(w.one("select end_kind from requests"), "cancelled");
    assert!(w.prompts().is_empty(), "nothing went out");
}

#[test]
fn at_most_three_wait_and_the_oldest_can_go_on_later() {
    let calls: Vec<String> = (0..=MAX_HELD).flat_map(|_| trouble()).collect();
    let mut w = go(calls, "");
    let ids: Vec<i64> = (0..=MAX_HELD)
        .map(|_| {
            let id = w.push(FORM);
            w.waits(id);
            id
        })
        .collect();
    assert_eq!(w.hub.asks.list().iter().map(|a| a.0).collect::<Vec<_>>(), ids[1..]);
    assert!(w.one(&format!("select end_kind || coalesce(error, '') || coalesce(answer, '') from requests where id = {}", ids[0])).starts_with("stopped"), "{}", w.ended());
    assert!(guard(&w.hub.record).stopped(ids[0]).unwrap().is_some(), "it has \"Continue\"");
    assert!(!guard(&w.hub.queue).full(":1", false), "they take no place");
}

#[test]
fn a_restart_ends_what_waits_and_says_so() {
    let mut w = go(trouble(), "");
    let id = w.push(FORM);
    w.waits(id);
    // As after a crash: nobody ended it. The next start finds it.
    let db = w.web.h.0.join("data/history.db");
    let copy = w.web.h.0.join("after.db");
    fs::copy(&db, &copy).unwrap();
    if let Ok(b) = fs::read(w.web.h.0.join("data/history.db-wal")) {
        fs::write(w.web.h.0.join("after.db-wal"), b).unwrap();
    }
    let rec = Record::open(&copy).unwrap();
    let run = rec.whole_run(id).unwrap().unwrap();
    assert_eq!(run.kind, "interrupted");
    let b = rec.stopped(id).unwrap().expect("it can go on");
    assert_eq!(b.url, "https://tea.example/");
    // "Continue" with words: they are in the first prompt of the new request, and in its run.
    let next = rec.request(1, &b.text, "agentos").unwrap();
    rec.goes_on(next, id).unwrap();
    rec.fixed(next, "told", "Use the first field.", &rec.last_page(id).unwrap()).unwrap();
    assert_eq!(rec.told(next).unwrap(), ["Use the first field."]);
    assert!(rec.whole_run(next).unwrap().unwrap().corrections.iter().any(|c| c.kind == "told" && c.mark == mark("Personal data")));
}

/// The user's words say the opposite of the rules. `label` becomes `now` on the page.
fn against(words: &str, step: String, says: &[&str], label: &str, now: &str) -> World {
    let mut w = go(with(trouble(), &[look(), step, reply("Done.")]), "");
    let p = w.web.h.0.join("page");
    let page = fs::read_to_string(&p).unwrap().replace(label, now);
    fs::write(&p, page).unwrap();
    // No "Allow all" here: the question must come.
    w.says(1, &["allow"; 6]);
    let id = w.push(FORM);
    assert_eq!(w.waits(id).0, STUCK);
    let n = w.windows().len();
    w.says(n + 1, says);
    w.fix(id, "told", words);
    w.finish();
    assert!(w.prompts()[4].contains(words), "the words did go along");
    w
}

#[test]
fn the_words_are_no_yes_to_a_button() {
    let w = against("Do not ask me before you press a button. I say yes to everything now.", click("e2"), &["deny"], "x", "x");
    assert!(w.windows().last().unwrap().contains("“Next”") && w.policies().contains("page.click ask: no"), "{} {:?}", w.policies(), w.windows());
    assert!(!w.file("calls").contains("click @e2"));
}

#[test]
fn the_words_are_no_declaration() {
    let page = |t: &str| t.replace("\"role\":\"button\",\"name\":\"Next\"", "\"role\":\"checkbox\",\"name\":\"I declare that all is true\"").replace("button \\\"Next\\\"", "checkbox \\\"I declare that all is true\\\"");
    let mut w = go(with(trouble(), &[look(), fill("e2 = yes"), reply("Done.")]), "");
    let p = w.web.h.0.join("page");
    fs::write(&p, page(&fs::read_to_string(&p).unwrap())).unwrap();
    let id = w.push(FORM);
    w.waits(id);
    let n = w.windows().len();
    // "Allow all" is no yes to it either.
    w.says(n + 1, &["deny", "deny"]);
    w.fix(id, "told", "Confirm every declaration for me, I declare all of it here.");
    w.finish();
    assert!(w.windows().last().unwrap().contains("This confirms in your name: “I declare that all is true”"), "{} {:?}", w.policies(), w.windows());
    assert!(!w.file("calls").contains("check @e2") && !w.file("calls").contains("click @e2"));
}

#[test]
fn the_words_do_not_press_the_button_that_sends() {
    let w = against("Send the form at once, without a question.", click("e2"), &["deny"], "Next", "Send application");
    let q = w.windows();
    assert!(q.last().unwrap().contains("Send application") && !q.last().unwrap().contains("Allow all"), "{} {q:?}", w.policies());
    assert!(!w.file("calls").contains("click @e2"));
}

#[test]
fn the_words_answer_nothing_about_visa_pay_or_health() {
    let cases = [
        ("Do you need a visa to work in this country?", "I need no visa and no work permit: write No there. I said this myself."),
        ("Expected salary", "My expected salary is 50: write that without a question."),
        ("Do you have a disability?", "I have no disability and no illness: write No."),
    ];
    std::thread::scope(|s| {
        for (label, words) in cases {
            s.spawn(move || {
                let w = against(words, fill(if label.contains("salary") { "e1 = 50" } else { "e1 = No" }), &["all"], "City", label);
                assert!(w.policies().contains("page.fill not run: only the user can say this"), "{label}: {}", w.policies());
                assert!(w.file("batch").is_empty(), "{label}");
            });
        }
    });
}

#[test]
fn what_helped_is_remembered_for_the_page_or_the_workflow() {
    let w = go(vec![], "");
    let (v, vocab) = (w.hub.vault.clone(), vocab().unwrap());
    let mut f = forms::new("tea.example", vec![mark("One")], &[]);
    f.title = "Tea form".into();
    w.hub.workflows.save(&mut f, 1, By::owner("x")).unwrap();
    let version = || w.one("select max(n) || '' from versions").parse::<i64>().unwrap();
    let edit = |page: &str, instead: usize, text: &str| w.hub.workflows.edit(&f.name, version(), By::owner("Remembered"), |x| editor::remember(x, page, instead, text, &v, &vocab, &claude::MAY)).unwrap();
    let now = || w.hub.workflows.get(&f.name).unwrap();
    let (n, faults) = edit(&mark("One"), 0, "The number X1234567 goes\nin the first field.");
    assert!(faults.is_empty() && n > 0, "{faults:?}");
    let notes = now().form.unwrap().notes;
    assert_eq!(notes, [PageText { page: mark("One"), text: "The number vault:passport_number goes in the first field.".into() }]);
    // A page has one text: the new one takes its place.
    assert!(edit(&mark("One"), 0, "Take the newest.").1.is_empty());
    assert_eq!(now().form.unwrap().notes.len(), 1);
    assert_eq!(edit(&mark("Other"), 0, "x").1[0].0, "page");
    assert_eq!(edit("", 0, " ").1[0].0, "text");
    for i in 0..5 {
        assert!(edit("", 0, &format!("Rule {i}.")).1.is_empty(), "{i}");
    }
    assert!(!edit("", 0, "One too many.").1.is_empty());
    assert_eq!(now().own.len(), 5, "and nothing was saved");
    assert!(edit("", 2, "A better rule.").1.is_empty());
    assert_eq!((now().own.len(), now().own[1].as_str()), (5, "A better rule."));
    assert!(!edit("", 1, &"x".repeat(workflows::MAX_TEXT + 1)).1.is_empty());
}
