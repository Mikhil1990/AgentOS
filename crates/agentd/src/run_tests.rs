//! The data of a whole run (D107). Scripts stand in for Claude, the browser and the question window. All
//! names and values are made up.

use std::fs;

use super::ask_tests::{World, world};
use super::form_tests::{FORM, WORDS, click, go, say, way};
use super::vault_tests::{call, fill, opened, reply};
use super::*;
use crate::runs::Run;

impl World {
    fn whole(&self, id: i64) -> Run {
        guard(&self.hub.record).whole_run(id).unwrap().unwrap()
    }
    /// Number, who made it, and what is new, of all versions.
    fn versions(&self) -> String {
        self.one("select group_concat(n || ' ' || made_by || ': ' || what, ' | ') from (select * from versions order by name, n)")
    }
}

#[test]
fn a_run_of_claude_says_page_step_and_who_decided() {
    let mut calls = way();
    calls.push(WORDS.into());
    let mut w = go(calls, "");
    let id = w.push(FORM);
    say(&mut w, id);
    w.finish();
    let (f, _) = w.learned_form();
    let r = w.whole(id);
    assert_eq!((r.claude, r.kind.as_str(), r.workflow.as_str(), r.version, r.stuck.clone()), (true, "reply", f.name.as_str(), 1, None));
    assert_eq!((r.questions, r.corrections.iter().filter(|c| c.kind == "answer").count()), (5, 5));
    let l: Vec<String> = r.steps.iter().map(|s| format!("{} @{} {}{}", s.action, s.page, s.who, if s.error.is_empty() { "" } else { " !" })).collect();
    let all = l.join("\n");
    assert_eq!((l[0].as_str(), l[1].as_str(), l[2].as_str()), ("web.open @Personal data model", "tabs.get @Personal data model", "ask @Personal data owner"), "{all}");
    for x in ["page.fill @Personal data ", "page.click @Personal data ", "page.fill @Papers of Quillfeather Zed owner", "page.click @Review owner"] {
        assert!(l.iter().any(|s| s.starts_with(x)), "{x} in {all}");
    }
    // The mark is the one that the workflow has.
    assert!(r.steps.iter().any(|s| f.form.as_ref().unwrap().pages.contains(&s.mark)) && r.steps.iter().all(|s| s.seconds >= 0.0));
    // Three windows were shown; "Allow all" did the rest.
    assert_eq!((r.approvals, r.refusals), (3, 0), "{}", w.policies());
    assert!(r.seconds > 0.0 && r.waited <= r.seconds + 1.0);
    // Each question stands at the step that asked it.
    assert_eq!(r.steps.iter().map(|s| s.asked.len()).sum::<usize>(), 5);
    // The line in the history says the same as the whole run.
    let b = guard(&w.hub.record).history_of(&r.workflow, 5).unwrap().runs.remove(0);
    assert_eq!((b.request, b.version, b.seconds, b.waited, b.questions, b.stuck), (id, r.version, r.seconds, r.waited, r.questions, r.stuck.clone()));
    // Three pages, and the words of Claude: still one version.
    assert_eq!(w.versions(), "1 claude: Claude did this form and found the words for it");
    w.no_secret();
}

#[test]
fn a_run_that_goes_on_is_one_run_and_says_where_it_stuck() {
    let mut calls = way();
    calls.truncate(9);
    let mut w = go(calls, "4");
    let id = w.push(FORM);
    say(&mut w, id);
    w.finish();
    let r = w.whole(id);
    let s = r.stuck.unwrap();
    assert_eq!((s.why.as_str(), s.page.as_str(), s.call), (why::STEPS, "Personal data", r.steps.last().unwrap().call));
    // The pages that it did not reach, from the workflow; the last one sends.
    let mut f = forms::new("jobs.example", ["Personal data", "Papers", "Review"].map(crate::sites::mark).to_vec(), &[]);
    f.form.as_mut().unwrap().finished = true;
    let ahead: Vec<bool> = w.whole(id).with(&f, None).ahead.iter().map(|a| a.sends).collect();
    assert_eq!(ahead, [false, true]);
    // Another request goes on from it. Asked for either one, it is the same run.
    let rec = guard(&w.hub.record);
    let next = rec.request(1, FORM, "agentos").unwrap();
    rec.goes_on(next, id).unwrap();
    rec.run(next).unwrap();
    rec.end(next, "reply", "Done.", None).unwrap();
    drop(rec);
    let (a, b) = (w.whole(id), w.whole(next));
    assert_eq!(a, b);
    // A model that still thinks did nothing wrong.
    let rec = guard(&w.hub.record);
    let now = rec.request(1, "x", "agentos").unwrap();
    rec.turn(now, 1, "{}").unwrap();
    let r = rec.whole_run(now).unwrap().unwrap();
    assert_eq!((r.steps.len(), r.steps[0].call, r.steps[0].error.as_str(), r.stuck), (1, 0, "", None));
    drop(rec);
    // In the history of its workflow it is one line.
    let rec = guard(&w.hub.record);
    rec.workflow(id, "f").unwrap();
    rec.workflow(next, "f").unwrap();
    let h = rec.history_of("f", 10).unwrap();
    assert_eq!((h.runs.len(), h.runs[0].request, h.runs[0].stuck.is_none()), (1, next, true));
    assert!(rec.history_of("other", 10).unwrap().runs.is_empty());
    assert_eq!(rec.whole_run(next).unwrap().unwrap().nth, 1);
    drop(rec);
    assert_eq!((a.id, a.requests.as_slice(), a.kind.as_str(), a.stuck.is_none(), a.workflow.is_empty()), (id, &[id, next][..], "reply", true, false));
}

#[test]
fn each_end_has_its_reason() {
    let ends = |answers: &[&str], say: &str| {
        let mut w = world("claude_steps: 3", answers);
        fs::write(w.web.h.0.join("say"), format!("{say}\n")).unwrap();
        let id = w.push("Open it");
        w.finish();
        w.whole(id)
    };
    let open = call("web.open", &[("url", "https://bad.example/x")]);
    let r = ends(&[&open, &reply("You said no.")], "deny");
    assert_eq!((r.stuck.unwrap().why.as_str(), r.refusals, r.approvals, r.corrections[0].kind.as_str()), (why::REFUSED, 1, 0, "refused"));
    // Looking again after a failed step does not make it good.
    let r = ends(&[&open, &call("tabs.find", &[]), &reply("I cannot.")], "deny");
    assert_eq!(r.stuck.unwrap().why, why::REFUSED);
    let r = ends(&["no call", "no call", "no call"], "allow");
    assert!(r.stuck.unwrap().why == why::FAILED && r.steps.len() == 3 && r.steps[0].error == "bad_call");
    // A question that nobody answered, a stop, and a crash.
    let q = call("ask", &[("question", "Which day?")]);
    let mut w = world("", &[&q]);
    let id = w.push("x");
    w.run();
    assert!(w.whole(id).stuck.is_none() && w.whole(id).end == 0, "it is not over");
    w.hub.stop_ask(id);
    assert_eq!(w.whole(id).stuck.unwrap().why, why::QUESTION);
    let id = w.push("y");
    let r = crate::record::Record::open(&w.web.h.0.join("data/history.db")).unwrap();
    assert_eq!(r.whole_run(id).unwrap().unwrap().stuck.unwrap().why, why::ENDED);
    assert!(r.whole_run(99).unwrap().is_none());
}

#[test]
fn each_change_of_a_workflow_is_a_version() {
    let w = world("", &[]);
    let (s, v) = (&w.hub.workflows, vocab().unwrap());
    let mut f = forms::new("jobs.example", vec![crate::sites::mark("One")], &[]);
    f.asks = vec![forms::asked("Which city?", &[], Some("city")).unwrap()];
    // Two pages in one run, then another run.
    s.save(&mut f, 1, By::run("app", 7, "1 page known".into())).unwrap();
    let page = |n: &str| crate::sites::mark(n);
    s.update(&f.name, By::run("app", 7, "2 pages known".into()), |w| w.form.as_mut().unwrap().pages.push(page("Two"))).unwrap();
    s.update(&f.name, By::run("app", 8, "3 pages known".into()), |w| w.form.as_mut().unwrap().pages.push(page("Three"))).unwrap();
    // A mark of the user is no new text, an answer is, also within a run.
    s.marked(&f.name, 9, "good", false).unwrap();
    s.update(&f.name, By::owner("always"), |w| w.asks[0].set("Riverton")).unwrap();
    assert_eq!(w.versions(), "1 app: 2 pages known | 2 app: 3 pages known | 3 owner: always");
    // By hand in the file: it is seen before the next use, once.
    let p = w.web.h.0.join(format!("data/workflows/web/{}.yaml", f.name));
    let t = fs::read_to_string(&p).unwrap();
    fs::write(&p, t.replace("Fill in a form at", "Apply at").replace("# finished:", "# my own words:")).unwrap();
    let now = s.all(&v, &claude::MAY).remove(0);
    s.seen(&now).unwrap();
    s.seen(&now).unwrap();
    assert!(w.versions().ends_with("| 4 owner: Changed in the file"), "{}", w.versions());
    let rec = guard(&w.hub.record);
    let id = rec.request(1, "x", "agentos").unwrap();
    rec.workflow(id, &f.name).unwrap();
    assert_eq!(rec.whole_run(id).unwrap().unwrap().version, 4);
    drop(rec);
    // Removed and learned again: the numbers go on.
    s.remove(&f.name, 5).unwrap();
    s.save(&mut f, 6, By::run("app", 12, "again".into())).unwrap();
    assert!(w.versions().ends_with("| 5 app: again"));
}

#[test]
fn a_call_finds_its_step_of_the_workflow() {
    let way: Vec<String> = forms::steps().into_iter().map(|s| s.action).collect();
    let mut at = 0;
    let l: Vec<usize> = ["web.open", "page.fill", "page.fill", "vault.get", "page.click", "tabs.get", "page.fill", "page.click", "reply"].iter().filter_map(|a| step_of(&way, at, a).inspect(|s| at = *s)).collect();
    assert_eq!(l, [1, 3, 3, 4, 2, 3, 4, 5]);
}

#[test]
fn a_field_that_the_owner_changed_is_noted() {
    let [a, b] = opened();
    let mut w = go(vec![a, b, fill("e1 = vault:city"), click("e2"), reply("One page.")], "");
    let h = w.web.h.0.clone();
    // The page has the value; then, while the next question is open, another one stands there.
    let field = |v: &str| format!("[{{\"box\":[1,1,1,1],\"checked\":null,\"empty\":false,\"untaken\":false,\"value\":\"{v}\"}}]");
    fs::write(h.join("fields"), field("Riverton")).unwrap();
    fs::write(h.join("say.1"), "allow\n").unwrap();
    w.push(FORM);
    let t = Instant::now();
    while !w.policies().contains("page.fill ask") && t.elapsed() < Duration::from_secs(20) {
        w.run();
        if w.file("windows").lines().count() == 1 {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fs::write(h.join("fields"), field("Lakeside")).unwrap();
    w.finish();
    let r = w.whole(1);
    let l: Vec<_> = r.corrections.iter().filter(|c| c.kind == "field").map(|c| c.what.as_str()).collect();
    assert_eq!(l, ["City"], "{} {:?}", w.policies(), r.corrections);
}

#[test]
fn a_history_from_before_versions_opens_and_gives_a_run() {
    let h = crate::tests::home();
    let db = h.0.join("old.db");
    // The tables as they were before D107.
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "create table setups (id integer primary key, first_used integer not null, text text not null unique);
         create table requests (id integer primary key, setup_id integer not null references setups(id), started_ms integer not null, ended_ms integer,
           continues integer references requests(id), request text not null, state text, tools text, end_kind text, answer text, error text, rating text,
           rating_note text, rated_ms integer, program text, run_ms integer, undo integer, teacher text, workflow text, goes_on integer);
         create table turns (id integer primary key, request_id integer not null references requests(id), n integer not null, started_ms integer not null, ended_ms integer,
           body text not null, raw_reply text, thinking text, content text, call text, finish text, error text,
           cache_n integer, prompt_n integer, prompt_ms real, predicted_n integer, predicted_ms real, unique (request_id, n));
         create table calls (id integer primary key, turn_id integer not null references turns(id), started_ms integer not null, ended_ms integer,
           action text not null, args text not null, args_used text not null, policy text, user_answer text, result_shown text, result_full text);
         insert into setups values (1, 0, 'old');
         insert into requests (id, setup_id, started_ms, ended_ms, run_ms, request, end_kind, workflow, program) values (1, 1, 1000, 9000, 2000, 'x', 'stopped', 'travel', 'agentos');
         insert into turns (id, request_id, n, started_ms, ended_ms, body) values (1, 1, 1, 2000, 3000, '{}');
         insert into calls values (1, 1, 3000, 4000, 'web.open', '{}', '{}', 'allow', null, '<result>{\"ok\":false,\"error\":\"unavailable\"}</result>', '');",
    )
    .unwrap();
    drop(c);
    let r = crate::record::Record::open(&db).unwrap().whole_run(1).unwrap().unwrap();
    assert_eq!((r.workflow.as_str(), r.version, r.seconds, r.steps[0].seconds, r.steps[0].error.as_str()), ("travel", 0, 7.0, 2.0, "unavailable"));
    assert_eq!(r.stuck.unwrap(), crate::runs::Stuck { call: 1, page: String::new(), why: why::FAILED.into() });
}
