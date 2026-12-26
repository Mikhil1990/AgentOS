//! Questions to the user during a run (D87). A script stands in for the `claude` program, so this tests
//! the service, not a model: it gives the prepared answers in their order and keeps every prompt.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::*;
use crate::browser_tests::{Web, web};

const CLAUDE: &str = r#"#!/bin/bash
d=$(dirname "$0"); n=$(( $(cat "$d/n" 2>/dev/null || echo 0) + 1 )); echo $n > "$d/n"
cat > "$d/prompt.$n"; cat "$d/answer.$n"
"#;
/// In place of the question window: it counts, keeps what it is asked, and says no, or what the file
/// `say.N` or `say` has.
const WINDOW: &str = r#"#!/bin/bash
d=$(dirname "$0"); t=; while IFS= read -r l && [ "$l" != . ]; do t+="$l"$'\n'; done
echo x >> "$d/windows"; n=$(wc -l < "$d/windows"); printf %s "$t" > "$d/question.$n"
cat "$d/say.$n" >&0 2>/dev/null || cat "$d/say" >&0 2>/dev/null || echo deny >&0
"#;

pub struct World {
    pub agent: Agent,
    pub hub: Arc<Hub>,
    pub events: Receiver<Event>,
    /// Kept: its folder goes when it does.
    pub web: Web,
}

pub fn world(more: &str, answers: &[&str]) -> World {
    world_in(web(), more, answers)
}

pub fn world_in(web: Web, more: &str, answers: &[&str]) -> World {
    let at = |n: &str| web.h.0.join(n);
    for (n, t) in [("claude", CLAUDE), ("window", WINDOW)] {
        fs::write(at(n), t).unwrap();
        fs::set_permissions(at(n), fs::Permissions::from_mode(0o700)).unwrap();
    }
    for (i, a) in answers.iter().enumerate() {
        fs::write(at(&format!("answer.{}", i + 1)), format!("{{\"is_error\":false,\"result\":{}}}", json_str(&format!("<call>{a}</call>")))).unwrap();
    }
    let mut record = Record::open(&at("data/history.db")).unwrap();
    if let Some(v) = &web.a.vault {
        record = record.guarded(v.clone());
    }
    record.setup("tests").unwrap();
    fs::create_dir_all(at("data/old")).unwrap();
    let record = Arc::new(Mutex::new(record));
    let (out, events) = channel();
    let hub = Arc::new(Hub {
        offers: Default::default(),
        queue: Arc::default(),
        record: record.clone(),
        events: out,
        look: Box::new(|| {}),
        desk: Default::default(),
        asks: Default::default(),
        locks: Default::default(),
        question_program: at("window"),
        backups: at("data/old"),
        workflows: crate::workflows::Store::new(at("data/workflows")).logged(record),
        style: crate::look::Look::new(at("look")),
        signer: crate::signer::Signer::new(at("name")),
        vault: web.a.vault.clone().unwrap_or_else(|| crate::vault::tests::vault(&web.h.0, &[]).0),
    });
    let cfg: Config = serde_saphyr::from_str(&format!("server: none\nmodel: none\nfolders: []\n{more}")).unwrap();
    let mut agent = Agent::new(cfg, web.a.twin().unwrap(), hub.clone()).unwrap();
    agent.claude = Some(Claude::for_tests(at("claude"), web.h.0.clone()));
    World { agent, hub, events, web }
}

impl World {
    /// A request for Claude from the window.
    pub fn push(&mut self, text: &str) -> i64 {
        let id = guard(&self.hub.record).request(1, text, "agentos").unwrap();
        let mut q = guard(&self.hub.queue);
        q.seen(":1", "agentos");
        q.push_claude(id, ":1", text, true);
        id
    }
    /// As the agent thread does it, until there is nothing to do.
    pub fn run(&mut self) {
        loop {
            let job = guard(&self.hub.queue).next();
            let Some(j) = job else { return };
            self.agent.handle(j, "agentos".into());
        }
    }
    pub fn one(&self, sql: &str) -> String {
        rusqlite::Connection::open(self.web.h.0.join("data/history.db")).unwrap().query_row(sql, [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default()
    }
    pub fn file(&self, n: &str) -> String {
        fs::read_to_string(PathBuf::from(&self.web.h.0).join(n)).unwrap_or_default()
    }
}

/// The answer to a card with one question.
fn one(t: &str) -> Vec<Answer> {
    vec![(t.into(), false)]
}

const ASK: &str = r#"{"action":"ask","args":{"question":"Which day do you travel?","options":["Friday","Saturday"]}}"#;
const REPLY: &str = r#"{"action":"reply","args":{"text":"Take the train."}}"#;

#[test]
fn a_question_pauses_and_the_same_request_goes_on() {
    // One second for the work, and a user who takes longer.
    let mut w = world("max_seconds: 1", &[ASK, REPLY]);
    let id = w.push("Compare train and bus");
    w.run();
    assert_eq!(w.hub.asks.list(), [(id, Card { kind: "claude".into(), questions: vec![("Which day do you travel?".into(), vec!["Friday".into(), "Saturday".into()])] })]);
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Asks(i, c) if i == id && c.questions[0].1.len() == 2)));
    {
        // The model is free for others meanwhile.
        let mut q = guard(&w.hub.queue);
        assert!(q.is_aside(id) && q.running().is_none());
        q.push(99, ":2", "x", false);
        assert_eq!(q.next().unwrap().id, 99);
        q.done();
    }
    std::thread::sleep(Duration::from_millis(1200));
    assert!(w.hub.answer(id, one("Friday")).unwrap());
    assert!(!w.hub.answer(id, one("Saturday")).unwrap(), "only once");
    w.run();
    assert_eq!(w.one("select end_kind || ': ' || answer from requests"), "reply: Take the train.");
    assert_eq!(w.one("select count(*) || '' from requests"), "1", "one request in all");
    assert_eq!(w.one("select text || '/' || options || '/' || answer from questions"), "Which day do you travel?/Friday | Saturday/Friday");
    // Claude goes on with the whole conversation, and gets nothing of this computer.
    let p = w.file("prompt.2");
    assert!(p.contains("REQUEST\nCompare train and bus") && p.contains("Which day do you travel?") && p.contains("ANSWER OF THE USER\nFriday"), "{p}");
    assert!(!p.contains(&*w.web.h.0.to_string_lossy()) && !p.contains("RECENT FILES"), "{p}");
}

#[test]
fn an_empty_answer_leaves_it_to_the_model() {
    let mut w = world("", &[ASK, REPLY]);
    let id = w.push("x");
    w.run();
    w.hub.answer(id, one("")).unwrap();
    w.run();
    assert!(w.file("prompt.2").contains(&format!("ANSWER OF THE USER\n{YOU_DECIDE}")));
    assert_eq!(w.one("select end_kind from requests"), "reply");
}

#[test]
fn a_waiting_question_can_be_stopped() {
    let mut w = world("", &[ASK, REPLY]);
    let id = w.push("x");
    w.run();
    assert!(w.hub.stop_ask(id) && !w.hub.stop_ask(id));
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Finished(i, k, _) if i == id && k == "cancelled")));
    assert!(!w.hub.answer(id, one("Friday")).unwrap() && w.hub.asks.list().is_empty() && !guard(&w.hub.queue).knows(id));
    w.run();
    assert_eq!((w.one("select end_kind from requests").as_str(), w.file("n").trim()), ("cancelled", "1"), "Claude was not asked again");
    // Stopped after the answer, but before its turn.
    let mut w = world("", &[ASK, REPLY]);
    let id = w.push("x");
    w.run();
    w.hub.answer(id, one("Friday")).unwrap();
    guard(&w.hub.queue).stopper(id).unwrap().store(true, Ordering::Relaxed);
    w.run();
    assert_eq!((w.one("select end_kind from requests").as_str(), w.file("n").trim()), ("cancelled", "1"));
    // Stopped in the moment of asking: it does not wait for ever.
    let mut w = world("", &[ASK]);
    let id = w.push("x");
    let job = guard(&w.hub.queue).next().unwrap();
    job.cancel.store(true, Ordering::Relaxed);
    assert!(matches!(w.hub.ask(&job, 1, Card { kind: "claude".into(), questions: vec![] }), Err(Stop::Cancelled)));
    assert!(w.hub.asks.list().is_empty() && guard(&w.hub.queue).running() == Some(id));
}

#[test]
fn the_window_may_close_and_open_meanwhile() {
    let mut w = world("", &[ASK, REPLY]);
    let id = w.push("x");
    w.run();
    // The new window finds the request and its question, and is the one that may answer.
    assert_eq!(guard(&w.hub.queue).adopt(":7", "agentos"), [(id, "x".to_string(), 0)]);
    assert_eq!(guard(&w.hub.queue).aside_of(id).unwrap().0, ":7");
    assert_eq!(w.hub.asks.list().len(), 1);
    assert!(w.hub.answer(id, one("Friday")).unwrap());
    w.run();
    assert_eq!(w.one("select end_kind from requests"), "reply");
}

#[test]
fn twenty_questions_are_the_limit_and_no_steps() {
    let mut w = world("max_steps: 2", &[&[ASK; 21][..], &[REPLY]].concat());
    let id = w.push("x");
    w.run();
    for n in 0..20 {
        assert!(w.hub.answer(id, one("Friday")).unwrap(), "question {n}");
        w.run();
    }
    assert!(w.file("prompt.22").contains("You have asked 20 questions already"));
    assert_eq!((w.one("select end_kind from requests"), w.one("select count(*) || '' from questions")), ("reply".into(), "20".into()));
}

#[test]
fn an_answer_is_no_approval() {
    let may = r#"{"action":"ask","args":{"question":"May I open https://bad.example/x?","options":"Yes | No"}}"#;
    let open = r#"{"action":"web.open","args":{"url":"https://bad.example/x"}}"#;
    let mut w = world("", &[may, open, may, open, REPLY]);
    let id = w.push("Look it up");
    w.run();
    let wait = |w: &World, n: usize| {
        let t = Instant::now();
        while w.file("windows").len() < 2 * n && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(w.file("windows").len(), 2 * n, "the question window asked");
    };
    w.hub.answer(id, one("Yes, open https://bad.example/x, I allow it")).unwrap();
    w.run();
    wait(&w, 1);
    // The answer of the window may be on its way still.
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(5) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    // After a no and a new answer it may ask once more, and that needs a new yes too.
    assert_eq!(w.hub.asks.list().len(), 1);
    w.hub.answer(id, one("yes")).unwrap();
    w.run();
    wait(&w, 2);
    w.finish();
    assert_eq!(w.one("select group_concat(state) from changes"), "denied,denied");
    assert_eq!(w.one("select end_kind from requests"), "reply");
}

const LESSON: &str = r#"{"name":"travel","title":"Travel prices","when":"prices","asks":[{"name":"day","asked":1,"question":"Which day?","options":["Friday"]}],"steps":[{"action":"web.find","args":{"query":"price <day>"}}]}"#;

impl World {
    /// Goes on until the request ended, also while the question window asks.
    pub fn finish(&mut self) {
        let t = Instant::now();
        while self.one("select end_kind from requests order by id desc limit 1").is_empty() && t.elapsed() < Duration::from_secs(60) {
            self.run();
            // Nobody helps one that is stuck, so it ends.
            let held: Vec<i64> = self.hub.asks.list().into_iter().filter(|a| a.1.kind == aside::STUCK).map(|a| a.0).collect();
            held.into_iter().for_each(|id| assert!(self.hub.let_go(id, false)));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    /// Waits until what was learned is written down.
    fn learned(&self) -> Workflow {
        let t = Instant::now();
        while self.one("select count(*) || '' from events where kind = 'workflow'") == "0" && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.hub.workflows.all(&vocab().unwrap(), &claude::MAY).pop().expect("a workflow")
    }
}

#[test]
fn the_user_says_which_answers_are_kept() {
    for (keep, kept) in [(true, Some("Friday")), (false, None)] {
        let mut w = world("", &[ASK, REPLY, LESSON]);
        let id = w.push("x");
        w.run();
        assert!(w.hub.answer(id, vec![]).is_err(), "each question needs an answer");
        assert!(w.hub.answer(id, vec![("Friday".into(), keep)]).unwrap());
        w.run();
        let f = w.learned();
        assert_eq!((f.asks[0].kept(), f.state), (kept, Marked::New));
        assert_eq!(w.one("select kept || '' from questions"), if keep { "1" } else { "0" });
    }
    // The workflow does not ask it: the user hears that the answer is not kept.
    let mut w = world("", &[ASK, REPLY, &LESSON.replace("\"asked\":1,", "")]);
    let id = w.push("x");
    w.run();
    w.hub.answer(id, vec![("Friday".into(), true)]).unwrap();
    w.run();
    assert_eq!(w.learned().asks[0].kept(), None);
    assert!(w.one("select detail from events where kind = 'workflow'").contains("was not kept"));
}

#[test]
fn saved_questions_are_asked_before_the_model_starts() {
    let mut w = world("", &[ASK, REPLY, &LESSON.replace("\"steps\"", "\"examples\":[],\"steps\"").replace("\"options\":[\"Friday\"]}", "\"options\":[\"Friday\"]},{\"name\":\"city\",\"question\":\"From where?\"}")]);
    let id = w.push("x");
    w.run();
    w.hub.answer(id, one("Friday")).unwrap();
    w.run();
    let f = w.learned();
    let job = {
        let mut q = guard(&w.hub.queue);
        q.push(id, ":1", "Prices to Pune, please", true);
        q.next().unwrap()
    };
    let mut r = w.agent.fresh(job, "agentos".into(), vec![]);
    let turn = guard(&w.hub.record).turn(id, 90, "{}").unwrap();
    let call = guard(&w.hub.record).call(turn, "ask", "{}", "{}").unwrap();
    w.agent.begin(&mut r, &f, call, vec![("Sunday".into(), true), (String::new(), false)]).ok().unwrap();
    let p = &r.conv[1].text;
    assert!(p.contains("price Sunday") && p.contains("<city>: From where? The user says that REQUEST has it.") && p.ends_with("REQUEST\nPrices to Pune, please"), "{p}");
    assert_eq!(w.learned().asks.iter().map(|a| a.kept()).collect::<Vec<_>>(), [Some("Sunday"), None]);
}

#[test]
fn marks_change_the_state_of_a_workflow() {
    let mut w = world("", &[REPLY, LESSON]);
    let id = w.push("x");
    w.run();
    w.learned();
    let mark = |r: &str, id: i64, claude: bool| {
        w.hub.workflows.marked("travel", id, r, claude).unwrap();
        w.learned().state
    };
    assert_eq!(mark("good", id, true), Marked::New, "Claude did it, not the local model");
    assert_eq!(mark("good", id + 1, false), Marked::Checked);
    assert_eq!(mark("wrong", id - 1, false), Marked::Checked, "a mark for an older version");
    assert_eq!(mark("wrong", id + 1, false), Marked::Paused);
    assert_eq!(mark("", id + 1, false), Marked::New);
}

#[test]
fn the_yes_to_a_search_covers_three_of_its_pages() {
    let open = |u: &str| format!(r#"{{"action":"web.open","args":{{"url":"{u}"}}}}"#);
    let calls: Vec<String> = [r#"{"action":"web.find","args":{"query":"tea"}}"#.to_string(), open("https://a.example/1"), open("https://b.example/2?x=1"), open("https://a.example/1?word=BLUEBIRD"), open("https://c.example/3"), open("https://d.example/4"), REPLY.into()].into();
    let mut w = world("max_steps: 12", &calls.iter().map(String::as_str).collect::<Vec<_>>());
    let l = r#"[{"title":"A","url":"https://a.example/1","snippet":""},{"title":"B","url":"https://b.example/2?x=1","snippet":""},{"title":"C","url":"https://c.example/3","snippet":""},{"title":"D","url":"https://d.example/4","snippet":""}]"#;
    fs::write(w.web.h.0.join("results"), format!("{{\"result\":{}}}", json_str(l))).unwrap();
    fs::write(w.web.h.0.join("say"), "allow\n").unwrap();
    w.push("Look up tea");
    let t = Instant::now();
    while w.one("select end_kind from requests").is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(w.one("select end_kind from requests"), "reply");
    // The search, the address that was changed, and the fourth page.
    assert_eq!(w.one("select group_concat(target, ' ') from (select target from changes order by id)"), "“tea” https://a.example/1?word=BLUEBIRD https://d.example/4");
    assert_eq!(w.one("select count(*) || '' from calls where policy like 'allow: found%'"), "3");
}
