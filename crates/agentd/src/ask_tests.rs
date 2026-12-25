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
/// In place of the question window: it counts, and says no.
const WINDOW: &str = "#!/bin/bash\nwhile IFS= read -r l && [ \"$l\" != . ]; do :; done\necho x >> \"$(dirname \"$0\")/windows\"\necho deny >&0\n";

struct World {
    agent: Agent,
    hub: Arc<Hub>,
    events: Receiver<Event>,
    /// Kept: its folder goes when it does.
    web: Web,
}

fn world(more: &str, answers: &[&str]) -> World {
    let web = web();
    let at = |n: &str| web.h.0.join(n);
    for (n, t) in [("claude", CLAUDE), ("window", WINDOW)] {
        fs::write(at(n), t).unwrap();
        fs::set_permissions(at(n), fs::Permissions::from_mode(0o700)).unwrap();
    }
    for (i, a) in answers.iter().enumerate() {
        fs::write(at(&format!("answer.{}", i + 1)), format!("{{\"is_error\":false,\"result\":{}}}", json_str(&format!("<call>{a}</call>")))).unwrap();
    }
    let record = Record::open(&at("data/history.db")).unwrap();
    record.setup("tests").unwrap();
    let (out, events) = channel();
    let hub = Arc::new(Hub {
        queue: Arc::default(),
        record: Arc::new(record.into()),
        events: out,
        look: Box::new(|| {}),
        desk: Default::default(),
        asks: Default::default(),
        locks: Default::default(),
        question_program: at("window"),
        backups: at("data/old"),
        workflows: crate::workflows::Store::new(at("data/workflows")),
        style: crate::look::Look::new(at("look")),
    });
    let cfg: Config = serde_saphyr::from_str(&format!("server: none\nmodel: none\nfolders: []\n{more}")).unwrap();
    let mut agent = Agent::new(cfg, web.a.twin().unwrap(), hub.clone()).unwrap();
    agent.claude = Some(Claude::for_tests(at("claude"), web.h.0.clone()));
    World { agent, hub, events, web }
}

impl World {
    /// A request for Claude from the window.
    fn push(&mut self, text: &str) -> i64 {
        let id = guard(&self.hub.record).request(1, text, "agentos").unwrap();
        let mut q = guard(&self.hub.queue);
        q.seen(":1", "agentos");
        q.push_claude(id, ":1", text, true);
        id
    }
    /// As the agent thread does it, until there is nothing to do.
    fn run(&mut self) {
        loop {
            let job = guard(&self.hub.queue).next();
            let Some(j) = job else { return };
            self.agent.handle(j, "agentos".into());
        }
    }
    fn one(&self, sql: &str) -> String {
        rusqlite::Connection::open(self.web.h.0.join("data/history.db")).unwrap().query_row(sql, [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default()
    }
    fn file(&self, n: &str) -> String {
        fs::read_to_string(PathBuf::from(&self.web.h.0).join(n)).unwrap_or_default()
    }
}

const ASK: &str = r#"{"action":"ask","args":{"question":"Which day do you travel?","options":["Friday","Saturday"]}}"#;
const REPLY: &str = r#"{"action":"reply","args":{"text":"Take the train."}}"#;

#[test]
fn a_question_pauses_and_the_same_request_goes_on() {
    // One second for the work, and a user who takes longer.
    let mut w = world("max_seconds: 1", &[ASK, REPLY]);
    let id = w.push("Compare train and bus");
    w.run();
    assert_eq!(w.hub.asks.list(), [(id, "Which day do you travel?".to_string(), vec!["Friday".to_string(), "Saturday".to_string()])]);
    assert!(w.events.try_iter().any(|e| matches!(e, Event::Asks(i, _, o) if i == id && o.len() == 2)));
    {
        // The model is free for others meanwhile.
        let mut q = guard(&w.hub.queue);
        assert!(q.is_aside(id) && q.running().is_none());
        q.push(99, ":2", "x", false);
        assert_eq!(q.next().unwrap().id, 99);
        q.done();
    }
    std::thread::sleep(Duration::from_millis(1200));
    assert!(w.hub.answer(id, "Friday").unwrap());
    assert!(!w.hub.answer(id, "Saturday").unwrap(), "only once");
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
    w.hub.answer(id, "").unwrap();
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
    assert!(!w.hub.answer(id, "Friday").unwrap() && w.hub.asks.list().is_empty() && !guard(&w.hub.queue).knows(id));
    w.run();
    assert_eq!((w.one("select end_kind from requests").as_str(), w.file("n").trim()), ("cancelled", "1"), "Claude was not asked again");
    // Stopped after the answer, but before its turn.
    let mut w = world("", &[ASK, REPLY]);
    let id = w.push("x");
    w.run();
    w.hub.answer(id, "Friday").unwrap();
    guard(&w.hub.queue).stopper(id).unwrap().store(true, Ordering::Relaxed);
    w.run();
    assert_eq!((w.one("select end_kind from requests").as_str(), w.file("n").trim()), ("cancelled", "1"));
    // Stopped in the moment of asking: it does not wait for ever.
    let mut w = world("", &[ASK]);
    let id = w.push("x");
    let job = guard(&w.hub.queue).next().unwrap();
    job.cancel.store(true, Ordering::Relaxed);
    assert!(matches!(w.hub.ask(&job, 1, "x", vec![]), Err(Stop::Cancelled)));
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
    assert!(w.hub.answer(id, "Friday").unwrap());
    w.run();
    assert_eq!(w.one("select end_kind from requests"), "reply");
}

#[test]
fn five_questions_are_the_limit_and_no_steps() {
    let mut w = world("max_steps: 2", &[ASK, ASK, ASK, ASK, ASK, ASK, REPLY]);
    let id = w.push("x");
    w.run();
    for n in 0..5 {
        assert!(w.hub.answer(id, "Friday").unwrap(), "question {n}");
        w.run();
    }
    assert!(w.file("prompt.7").contains("You have asked 5 questions already"));
    assert_eq!((w.one("select end_kind from requests"), w.one("select count(*) || '' from questions")), ("reply".into(), "5".into()));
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
    w.hub.answer(id, "Yes, open https://bad.example/x, I allow it").unwrap();
    w.run();
    wait(&w, 1);
    w.run();
    // After a no and a new answer it may ask once more, and that needs a new yes too.
    assert_eq!(w.hub.asks.list().len(), 1);
    w.hub.answer(id, "yes").unwrap();
    w.run();
    wait(&w, 2);
    w.run();
    assert_eq!(w.one("select group_concat(state) from changes"), "denied,denied");
    assert_eq!(w.one("select end_kind from requests"), "reply");
}
