//! Going on in the same request, and a workflow as a help (D113). Scripts stand in for Claude, the browser and
//! the question window. All values are made up.

use std::fs;

use super::ask_tests::{World, world};
use super::form_tests::{FORM, go, say, way};
use super::vault_tests::{opened, reply};
use crate::sites::mark;
use super::*;

const HELP: &str = r#"name: ask-the-way
title: "Open the jobs page"
when: "For requests to open a job page. It goes as far as the sign-in page."
inputs:
  - name: "address"
    about: "the web address"
steps:
  - action: web.open
    args: {url: "<address>"}
  - action: reply
    args: {text: "where it stopped"}
"#;

impl World {
    /// As `Send` of the window does it.
    fn send(&mut self, after: i64, text: &str, claude: bool, reference: &str) -> i64 {
        let id = {
            let rec = guard(&self.hub.record);
            let id = rec.request(1, text, "agentos").unwrap();
            if after != 0 {
                assert!(rec.may_follow(after).unwrap());
                rec.follows(id, after).unwrap();
            }
            if !reference.is_empty() {
                rec.refer(id, reference).unwrap();
            }
            id
        };
        let mut q = guard(&self.hub.queue);
        q.seen(":1", "agentos");
        assert!(claude);
        q.push_claude(id, ":1", text, true);
        drop(q);
        // A question window answers in a thread of its own.
        let t = Instant::now();
        while self.one(&format!("select end_kind from requests where id = {id}")).is_empty() {
            self.run();
            assert!(t.elapsed() < Duration::from_secs(20), "not over");
            std::thread::sleep(Duration::from_millis(10));
        }
        id
    }
    /// An earlier turn, as it stands in the record.
    fn done(&self, text: &str, claude: bool, answer: &str) -> i64 {
        let rec = guard(&self.hub.record);
        let id = rec.request(1, text, "agentos").unwrap();
        if claude {
            rec.teacher(id).unwrap();
        }
        rec.end(id, "reply", answer, None).unwrap();
        id
    }
    fn prompt(&self, n: usize) -> String {
        self.file(&format!("prompt.{n}"))
    }
}

#[test]
fn what_is_typed_below_an_answer_goes_on_in_the_same_request() {
    let second = reply("Signed in.");
    let third = reply("Done.");
    let mut w = world("", &[&second, &third]);
    let a = w.done("Apply for the gardener job", true, "The site wants you to sign in.");
    let b = w.send(a, "The account is there, sign in", true, "");
    let p = w.prompt(1);
    assert!(p.contains("EARLIER IN THIS REQUEST") && p.contains("Apply for the gardener job") && p.contains("The site wants you to sign in.") && p.contains("REQUEST\nThe account is there, sign in"), "{p}");
    let c = w.send(b, "Thank you", true, "");
    let p = w.prompt(2);
    assert!(p.contains("Turn 2, the user wrote: The account is there") && p.contains("Signed in.") && !p.contains("sign in.\n>>>"), "only the last answer: {p}");
    let rec = guard(&w.hub.record);
    let run = rec.whole_run(a).unwrap().unwrap();
    assert_eq!((run.requests.clone(), run.text.as_str(), run.answer.as_str()), (vec![a, b, c], "Apply for the gardener job", "Done."));
    assert_eq!(rec.past(10, 0).unwrap().len(), 1, "one line in the history");
}

#[test]
fn an_answer_of_the_local_model_goes_to_claude_only_after_a_yes() {
    for (yes, there) in [("deny", false), ("allow", true)] {
        let next = reply("All right.");
        let mut w = world("", &[&next]);
        fs::write(w.web.h.0.join("say"), format!("{yes}\n")).unwrap();
        let a = w.done("Read my note", false, "the note says banana");
        w.send(a, "Now do that", true, "");
        assert!(w.file("question.1").contains("banana"), "the user sees the exact text");
        let p = w.prompt(1);
        assert_eq!(p.contains("banana"), there, "{p}");
        assert!(p.contains("Read my note") && p.contains("Now do that"), "{p}");
    }
}

#[test]
fn a_workflow_as_a_help_does_not_say_how_far_and_is_not_changed_by_itself() {
    let [open, _] = opened();
    let end = reply("I made the account.");
    let mut w = world("", &[&open, &end]);
    fs::create_dir_all(w.web.h.0.join("data/workflows/web")).unwrap();
    fs::write(w.web.h.0.join("data/workflows/web/ask-the-way.yaml"), HELP).unwrap();
    let id = w.send(0, "Open https://tea.example/ and make an account there", true, "ask-the-way");
    let p = w.prompt(1);
    assert_eq!(w.one(&format!("select ifnull(error, '') from requests where id = {id}")), "");
    assert!(p.contains("WORKFLOW FOR REFERENCE") && p.contains("does not hold here") && p.contains("REQUEST\nOpen https://tea.example/"), "{p}");
    assert_eq!(w.file("n").trim(), "2", "Claude is not asked to write anything down");
    assert_eq!(w.one(&format!("select workflow from requests where id = {id}")), "ask-the-way");
}

#[test]
fn a_button_that_makes_an_account_always_asks() {
    for l in ["Create account", "Create an account", "Sign up", "Konto erstellen"] {
        assert!(crate::vault::makes_account(l), "{l}");
    }
    for l in ["Sign in", "Create invoice", "Next", "Account settings", "Design upload"] {
        assert!(!crate::vault::makes_account(l), "{l}");
    }
}

#[test]
fn a_longer_way_of_a_form_is_saved_only_after_a_yes() {
    let mut w = go(way(), "");
    let dir = w.web.h.0.join("data/workflows/web");
    fs::create_dir_all(&dir).unwrap();
    let short = format!("name: form-tea\ntitle: \"The first page\"\nwhen: \"For this form.\"\ninputs:\n  - name: \"address\"\n    about: \"the web address\"\nsteps:\n  - action: web.open\n    args: {{url: \"<address>\"}}\n  - action: page.fill\nform:\n  site: \"tea.example\"\n  finished: false\n  pages: [\"{}\"]\n", mark("Personal data"));
    fs::write(dir.join("form-tea.yaml"), &short).unwrap();
    let id = {
        let rec = guard(&w.hub.record);
        let id = rec.request(1, FORM, "agentos").unwrap();
        rec.refer(id, "form-tea").unwrap();
        id
    };
    {
        let mut q = guard(&w.hub.queue);
        q.seen(":1", "agentos");
        q.push_claude(id, ":1", FORM, true);
    }
    w.run();
    say(&mut w, id);
    w.finish();
    assert_eq!(fs::read_to_string(dir.join("form-tea.yaml")).unwrap(), short, "not changed by itself: {}", w.policies());
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Step(i, _, "offer", t) if i == id && t == "The first page")), "{}", w.ended());
    let (request, write) = guard(&w.hub.offers).pop().unwrap();
    assert_eq!(request, id);
    write(true);
    let f = w.agent.workflows().into_iter().find(|w| w.name == "form-tea").unwrap().form.unwrap();
    assert!(f.finished && f.pages.len() == 3, "{f:?}");
}
