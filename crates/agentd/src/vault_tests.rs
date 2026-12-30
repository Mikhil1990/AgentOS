//! The vault in a whole request (D104). Scripts stand in for Claude, the browser and the question window; the
//! keyring is one in memory. All values here are made up.

use std::fs;

use super::ask_tests::{World, world_in};
use super::*;
use crate::browser_tests::web;
use crate::vault::Trouble;
use crate::vault::tests::{Memory, vault};

pub const NO: &str = "X1234567";
const FORM: &str = r#"{"refs":{"e1":{"role":"textbox","name":"Passport number"},"e2":{"role":"textbox","name":"City"},"e3":{"role":"checkbox","name":"I declare that all is true"},"e4":{"role":"button","name":"Next"}},"snapshot":"- main\n  - paragraph\n    - StaticText \"Your number is X123-4567.\"\n  - textbox \"Passport number\" [ref=e1]\n  - textbox \"City\" [ref=e2]\n  - checkbox \"I declare that all is true\" [ref=e3]\n  - button \"Next\" [ref=e4]"}"#;

pub fn call(action: &str, args: &[(&str, &str)]) -> String {
    let args: Vec<(String, String)> = args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    format!("{{\"action\":{},\"args\":{}}}", json_str(action), args_json(&args))
}

pub fn reply(t: &str) -> String {
    call("reply", &[("text", t)])
}

pub fn opened() -> [String; 2] {
    [call("web.open", &[("url", "https://tea.example/")]), call("tabs.get", &[("tab", "b1"), ("what", "elements")])]
}

pub fn fill(t: &str) -> String {
    call("page.fill", &[("fields", t)])
}

pub fn start(values: &[(&str, bool, &str)], calls: &[String], says: &[&str]) -> (World, Memory) {
    let mut web = web();
    let h = web.h.0.clone();
    let (v, ring) = vault(&h, values);
    v.refresh();
    web.a.vault = Some(v.clone());
    web.a.browser.as_ref().unwrap().lock().unwrap().vault = Some(v);
    fs::write(h.join("page"), FORM).unwrap();
    fs::write(h.join("attrs"), "").unwrap();
    // As many as the fill has fields.
    let n = calls.iter().find(|c| c.contains("page.fill")).map_or(1, |c| c.matches(" = ").count());
    fs::write(h.join("fields"), format!("[{}]", vec![r#"{"box":[2,1,1,1],"checked":null,"empty":false,"untaken":false}"#; n].join(","))).unwrap();
    fs::write(h.join("tabs"), r#"{"tabs":[{"tabId":"t2","targetId":"B","title":"Form for X1234567","url":"https://tea.example/form?no=X1234567","active":true}]}"#).unwrap();
    for (i, s) in says.iter().enumerate() {
        fs::write(h.join(format!("say.{}", i + 1)), format!("{s}\n")).unwrap();
    }
    (world_in(web, "max_steps: 40", &calls.iter().map(String::as_str).collect::<Vec<_>>()), ring)
}

/// Goes on until a card of this kind is there, and answers it.
pub fn answer(w: &mut World, id: i64, kind: &str, with: &str) -> (String, Vec<String>) {
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    let (_, card) = w.hub.asks.list().pop().unwrap_or_else(|| panic!("no card: {:?}", w.prompts().last()));
    assert_eq!(card.kind, kind, "{card:?}");
    assert!(w.hub.answer(id, vec![(with.into(), false)]).unwrap());
    card.questions[0].clone()
}

impl World {
    pub fn ended(&self) -> String {
        self.one("select end_kind || ': ' || coalesce(answer, error) from requests order by id desc limit 1")
    }
    pub fn policies(&self) -> String {
        self.one("select group_concat(action || ' ' || policy, ' | ') from (select * from calls order by id)")
    }
    /// The secret stands nowhere: prompts, questions, events, history, workflows, command lines.
    pub fn no_secret(&self) {
        let h = &self.web.h.0;
        let mut texts: Vec<(String, String)> = self.events.try_iter().map(|e| ("event".into(), format!("{:?}", e.without(&self.hub.vault)))).collect();
        let mut look = vec![h.join("data")];
        while let Some(d) = look.pop() {
            for f in fs::read_dir(d).unwrap().flatten().map(|f| f.path()) {
                if f.is_dir() { look.push(f) } else { texts.push((f.display().to_string(), String::from_utf8_lossy(&fs::read(&f).unwrap()).into())) }
            }
        }
        for f in fs::read_dir(h).unwrap().flatten() {
            let n = f.file_name().into_string().unwrap();
            if n.starts_with("prompt.") || n.starts_with("question.") || n == "calls" {
                texts.push((n, fs::read_to_string(f.path()).unwrap()));
            }
        }
        assert!(texts.len() > 4);
        for (n, t) in texts {
            let bare: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
            assert!(!bare.to_lowercase().contains("x1234567"), "{n} holds the secret value:\n{t}");
        }
    }
}

#[test]
fn a_secret_goes_into_the_page_and_nowhere_else() {
    let [a, b] = opened();
    let calls = [a, b, fill("e1 = vault:passport_number\ne2 = vault:city"), call("tabs.get", &[("tab", "b1")]), call("page.click", &[("element", "e4")]), reply("I wrote X1234567 there.")];
    // "Allow all" at the first question; the secret value still asks.
    let (mut w, _) = start(&[("passport_number", true, NO), ("city", false, "Riverton")], &calls, &["all", "allow"]);
    w.push("Fill in https://tea.example/ with my passport x123 4567");
    w.finish();
    assert_eq!(w.ended(), "reply: I wrote vault:passport_number there.", "{}", w.policies());
    assert_eq!(w.file("batch").matches(NO).count(), 1, "the page got it: {}", w.file("batch"));
    assert!(w.file("calls").contains("fill @e2 -- Riverton"));
    let q = w.file("question.2");
    assert!(q.contains("tea.example gets a secret value of yours for the first time: passport_number") && q.contains("not shown here") && q.contains("Riverton"), "{q}");
    assert!(!q.contains("Allow all"), "one wrong click must not give it away: {q}");
    assert_eq!(w.file("windows").lines().count(), 2, "nothing else asked");
    assert!(w.hub.vault.may("tea.example", "passport_number") && !w.hub.vault.may("tea.example", "other") && !w.hub.vault.may("a.tea.example", "passport_number"));
    let p = w.prompts();
    assert!(!p[0].contains("MY DATA") && p[1].contains("vault:passport_number") && p[1].contains("city"), "the names come with the first page: {}", p[1]);
    assert!(p.iter().all(|p| !p.contains("Riverton")), "of a normal value only the name");
    assert!(p[4].contains("Your number is vault:passport_number") && p[4].contains("The page itself has the real secret value"), "{}", p[4]);
    w.no_secret();
}

#[test]
fn another_site_gets_nothing_without_a_yes() {
    let [a, b] = opened();
    let calls = [a, b, fill("e1 = vault:passport_number"), call("page.type", &[("element", "e1"), ("text", "vault:passport_number")]), reply("Done.")];
    let (mut w, _) = start(&[("passport_number", true, NO)], &calls, &["all", "deny", "deny"]);
    // A yes for other sites is none for this one.
    w.hub.vault.allow(&[("jobs.example".into(), "passport_number".into()), ("tea.example".into(), "tax_number".into())]).unwrap();
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert_eq!((w.ended().as_str(), w.file("batch").as_str()), ("reply: Done.", ""), "{}", w.policies());
    assert!(w.file("windows").lines().count() >= 2 && !w.hub.vault.may("tea.example", "passport_number"));
    assert!(!w.file("calls").contains("fill") && w.policies().contains("page.fill ask: no"), "{}", w.policies());
    w.no_secret();
}

#[test]
fn a_known_site_is_not_asked_about_again() {
    let [a, b] = opened();
    let (mut w, _) = start(&[("passport_number", true, NO)], &[a, b, fill("e1 = vault:passport_number"), reply("Done.")], &["all", "deny"]);
    w.hub.vault.allow(&[("tea.example".into(), "passport_number".into())]).unwrap();
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert_eq!(w.file("windows").lines().count(), 1, "{}", w.file("question.2"));
    assert!(w.file("batch").contains(NO));
    w.no_secret();
}

#[test]
fn a_secret_goes_only_over_https_and_into_a_plain_field() {
    let [_, b] = opened();
    let calls = [call("web.open", &[("url", "http://tea.example/")]), b, fill("e1 = vault:passport_number"), fill("e3 = vault:city"), fill("e2 = my vault:passport_number"), fill("e2 = vault:nothing"), call("files.find", &[("query", "vault:passport_number")]), reply("Done.")];
    let (mut w, _) = start(&[("passport_number", true, NO), ("city", false, "Riverton")], &calls, &["all"]);
    fs::write(w.web.h.0.join("tabs"), r#"{"tabs":[{"tabId":"t2","targetId":"B","title":"Form","url":"http://tea.example/form","active":true}]}"#).unwrap();
    w.push("Fill in http://tea.example/ for me");
    w.finish();
    assert_eq!((w.ended().as_str(), w.file("batch").as_str()), ("reply: Done.", ""), "{}", w.policies());
    let p = w.prompts().pop().unwrap();
    for t in ["only into a page with https", "takes only yes or no", "vault:<key> works only in page.fill"] {
        assert!(p.contains(t), "{t}: {p}");
    }
    w.no_secret();
}

#[test]
fn what_is_saved_is_not_asked_again() {
    let ask = |q: &str, k: &str| call("ask", &[("question", q), ("key", k)]);
    let [a, b] = opened();
    let calls = [
        a, b, ask("Which city do you live in?", "city"), ask("What is your notice period?", "notice_period"), fill("e2 = vault:notice_period"),
        ask("Do you declare that all is true?", "declaration"), reply("Done."),
        // Two tries to learn a workflow from it.
        reply("none"), reply("none"),
        ask("What is your notice period?", "notice_period"), ask("Do you declare that all is true?", "declaration"), reply("Done."),
    ];
    let (mut w, _) = start(&[("city", false, "Riverton")], &calls, &["all", "all", "all"]);
    let id = w.push("Fill in https://tea.example/ for me");
    // The city is saved, so the first card is about the next one.
    assert!(answer(&mut w, id, "claude:notice_period", "45 days").0.contains("notice period"));
    assert!(answer(&mut w, id, "claude", "Yes").0.contains("declare"));
    w.finish();
    assert!(w.file("calls").contains("fill @e2 -- 45 days"), "{}", w.policies());
    assert_eq!(w.hub.vault.all().iter().map(|e| e.key.clone()).collect::<Vec<_>>(), ["city", "notice_period"], "no declaration");
    let notes: Vec<String> = w.events.try_iter().filter_map(|e| if let Event::Step(_, _, "note", t) = e { Some(t) } else { None }).collect();
    assert!(notes.iter().any(|n| n.contains("Not asked") && n.contains("city")) && notes.last().is_some_and(|n| n.contains("New in My data: notice_period")), "{notes:?}");
    let t = Instant::now();
    while w.one("select count(*) || '' from events where kind = 'workflow'") == "0" && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    // The second time only the declaration is asked.
    let id = w.push("Fill in https://tea.example/ again");
    assert!(answer(&mut w, id, "claude", "Yes").0.contains("declare"));
    w.finish();
    assert!(w.ended() == "reply: Done." && w.policies().matches("not asked: in the vault").count() == 2, "{}", w.policies());
}

#[test]
fn a_secret_is_typed_into_the_window_only() {
    let ask = || call("ask", &[("question", "What is your passport number?")]);
    let [a, b] = opened();
    let (mut w, ring) = start(&[], &[a.clone(), b.clone(), ask(), fill("e1 = vault:passport_number"), reply("Done.")], &["all", "allow"]);
    // Before it is saved, nobody can know what to hide.
    let tabs = w.file("tabs");
    fs::write(w.web.h.0.join("tabs"), tabs.replace(NO, "1")).unwrap();
    fs::write(w.web.h.0.join("page"), FORM.replace("X123-4567", "1")).unwrap();
    let id = w.push("Fill in https://tea.example/ for me");
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    // What the window does: it writes the value itself, and tells the service only that it did.
    crate::vault::Keyring::write(&ring, "passport_number", true, NO).unwrap();
    fs::write(w.web.h.0.join("page"), FORM).unwrap();
    assert_eq!(answer(&mut w, id, "secret", NO).1, ["passport_number"]);
    w.finish();
    assert!(w.file("batch").contains(NO), "{}", w.policies());
    w.no_secret();
    // Not given: nothing is saved, and the model goes on without it.
    let (mut w, _) = start(&[], &[a, b, ask(), reply("Done.")], &["all"]);
    let id = w.push("Fill in https://tea.example/ for me");
    answer(&mut w, id, "secret", "");
    w.finish();
    assert!(w.prompts()[3].contains("I do not give this value") && w.hub.vault.all().is_empty());
}

#[test]
fn the_user_says_which_of_two_values_is_right() {
    let ask = || call("ask", &[("question", "Which city?"), ("key", "city")]);
    for (right, new) in [("Riverton", "Lakeside"), ("Lakeside", "Lakeside")] {
        let [a, b] = opened();
        let (mut w, _) = start(&[("city", false, "Riverton")], &[a, b, ask(), ask(), fill("e2 = Lakeside"), reply("Done.")], &["all"; 4]);
        let id = w.push("Fill in https://tea.example/ for me");
        // Asked again, because the saved one did not fit.
        answer(&mut w, id, "claude:city", new);
        assert_eq!(answer(&mut w, id, "vault", right).1, ["Lakeside", "Riverton"]);
        w.finish();
        assert_eq!(w.hub.vault.get("city").unwrap().value, right);
        assert!(w.ended() == "reply: Done." && w.file("calls").contains("fill @e2 -- Lakeside"), "{}", w.policies());
    }
}

#[test]
fn an_answer_without_a_key_is_saved_under_its_field() {
    let [a, b] = opened();
    let (mut w, _) = start(&[], &[a, b, call("ask", &[("question", "Where do you live?")]), fill("e2 = Lakeside"), reply("Done.")], &["all"; 3]);
    let id = w.push("Fill in https://tea.example/ for me");
    answer(&mut w, id, "claude", "Lakeside");
    w.finish();
    assert_eq!(w.hub.vault.get("city").map(|e| e.value).as_deref(), Some("Lakeside"), "{}", w.policies());
}

#[test]
fn without_the_keyring_no_page_is_read() {
    let [a, b] = opened();
    let ask = call("ask", &[("question", "What is your passport number?")]);
    let calls = [a, b, ask, reply("Done.")];
    // Locked before this program knew the secret: no page goes to a model.
    let (mut w, ring) = start(&[], &calls, &["all"; 3]);
    guard(&ring.0).0.push(("passport_number".into(), true, NO.into()));
    guard(&ring.0).1 = Some(Trouble::Locked);
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    let p = w.prompts();
    assert!(p.len() >= 4, "{} {}", w.ended(), w.policies());
    assert!(p.iter().all(|p| !p.contains("Your number is")) && p[1].contains("Web pages cannot be used") && p[3].contains("cannot give a secret value now"), "{}", p[3]);
    // No secret was ever used: the web works, only the vault does not.
    let (mut w, ring) = start(&[], &calls, &["all"; 3]);
    guard(&ring.0).1 = Some(Trouble::Missing);
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert!(w.prompts()[2].contains("Passport number") && w.prompts()[3].contains("cannot give a secret value now"), "{}", w.policies());
}

#[test]
fn claude_reads_a_normal_value_only_with_a_yes() {
    let read = |k: &str| call("vault.get", &[("key", k)]);
    let (mut w, _) = start(&[("passport_number", true, NO), ("city", false, "Riverton"), ("state", false, "Northland")], &[read("city"), read("state"), read("passport_number"), reply("Done.")], &["deny", "allow"]);
    w.push("Where do I live?");
    w.finish();
    let p = w.prompts().pop().unwrap();
    assert!(!p.contains("Riverton") && p.contains("Northland"), "{p}");
    assert!(w.file("question.1").contains("My data, city") && w.file("question.1").contains("Riverton"));
    assert_eq!(w.file("windows").lines().count(), 2, "a secret one is not even asked about");
    w.no_secret();
}

#[test]
fn a_request_that_goes_on_gets_keys_for_its_answers() {
    let [a, b] = opened();
    let ask = |q: &str, k: &str| call("ask", &[("question", q), ("key", k)]);
    let calls = [a, b, ask("Which city?", "city"), ask("What is your passport number?", "passport_number"), call("tabs.get", &[("tab", "b1")]), reply("Done.")];
    let mut web = web();
    let h = web.h.0.clone();
    let (v, ring) = vault(&h, &[]);
    web.a.vault = Some(v.clone());
    web.a.browser.as_ref().unwrap().lock().unwrap().vault = Some(v);
    fs::write(h.join("page"), FORM.replace("X123-4567", "1")).unwrap();
    fs::write(h.join("say"), "allow\n").unwrap();
    let mut w = world_in(web, "max_steps: 40\nclaude_steps: 3", &calls.iter().map(String::as_str).collect::<Vec<_>>());
    let old = w.push("Fill in https://tea.example/ for me");
    answer(&mut w, old, "claude:city", "Riverton");
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    crate::vault::Keyring::write(&ring, "passport_number", true, NO).unwrap();
    answer(&mut w, old, "secret", "saved");
    w.finish();
    let text = guard(&w.hub.record).stopped(old).unwrap().unwrap_or_else(|| panic!("{} {}", w.ended(), w.policies())).text;
    let first = w.prompts().len();
    let id = w.push(&text);
    guard(&w.hub.record).goes_on(id, old).unwrap();
    w.finish();
    let p = &w.prompts()[first];
    assert!(p.contains("The user answered: vault:city") && p.contains("The user answered: vault:passport_number") && !p.contains("Riverton"), "{p}");
    w.no_secret();
}

#[test]
fn a_saved_workflow_asks_for_no_secret_and_not_for_what_is_saved() {
    let steps = |action: &str| format!(r#"{{"name":"visa-form","title":"Visa form","when":"a form","asks":[{{"name":"city","asked":1,"question":"Which city?"}},{{"name":"passport_number","asked":2,"question":"What is your passport number?"}},{{"name":"declared","asked":3,"question":"Do you confirm that all is true?"}}],"steps":[{action}]}}"#);
    let fill = r#"{"action":"page.fill","args":{"fields":"City = <city>"}}"#;
    let find = r#"{"action":"web.find","args":{"query":"weather <city>"}}"#;
    let left = |values: &[(&str, bool, &str)], step: &str| {
        let (mut w, _) = start(values, &[], &[]);
        let mut wf = Workflow::from_answer(&steps(step), &vocab().unwrap(), &claude::MAY).unwrap();
        wf.asks[2].set("Yes");
        w.push("x");
        let job = guard(&w.hub.queue).next().unwrap();
        let mut r = w.agent.fresh(job, "agentos".into(), Vec::new());
        w.agent.from_vault(&mut r, &mut wf);
        wf.asks.iter().map(|a| a.kept().unwrap_or("asked").to_string()).collect::<Vec<_>>()
    };
    let all = [("city", false, "Riverton"), ("passport_number", true, NO)];
    // The secret one is asked later, in its own window; a declaration each time, also when an answer was kept.
    assert_eq!(left(&all, fill), ["vault:city", "vault:passport_number", "asked"]);
    assert_eq!(left(&[], fill), ["asked", "not asked yet; ask the user when the field is there", "asked"]);
    // The city of a search is not where the user lives.
    assert_eq!(left(&all[..1], find)[0], "asked");
}

#[test]
fn a_declaration_is_the_users_each_time() {
    let [a, b] = opened();
    let run = |c: String| {
        let (mut w, _) = start(&[], &[a.clone(), b.clone(), c, reply("Done.")], &["all", "deny"]);
        w.push("Fill in https://tea.example/ for me");
        w.finish();
        assert!(w.file("windows").lines().count() == 2 && w.file("question.2").contains("This confirms in your name: “I declare that all is true”"), "{}", w.policies());
        assert!(!w.file("calls").contains("check @e3") && !w.file("calls").contains("click @e3"), "{}", w.file("calls"));
    };
    run(fill("e3 = yes"));
    run(call("page.click", &[("element", "e3")]));
    // To take it back is no declaration.
    let (mut w, _) = start(&[], &[a, b, fill("e3 = no"), reply("Done.")], &["all", "deny"]);
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert_eq!(w.file("windows").lines().count(), 1);
}

#[test]
fn allow_all_is_not_offered_where_a_secret_goes() {
    let [a, b] = opened();
    let (mut w, _) = start(&[("passport_number", true, NO)], &[a, b, fill("e1 = vault:passport_number"), reply("Done.")], &["allow", "deny"]);
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert!(w.file("question.1").contains("Allow all") && !w.file("question.2").contains("Allow all") && w.file("question.2").contains("gets a secret value"));
    assert_eq!(w.file("batch"), "");
}

#[test]
fn a_button_that_was_disabled_may_be_pressed_after_the_field_is_filled() {
    let [a, b] = opened();
    let next = || call("page.click", &[("element", "e4")]);
    let calls = [a, b, next(), call("ask", &[("question", "Which city?")]), fill("e2 = Lakeside"), next(), next(), reply("Done.")];
    let (mut w, _) = start(&[], &calls, &["all"]);
    let page = w.web.h.0.join("page");
    fs::write(&page, FORM.replace("[ref=e4]", "[disabled, ref=e4]")).unwrap();
    let id = w.push("Fill in https://tea.example/ for me");
    let t = Instant::now();
    while w.hub.asks.list().is_empty() && t.elapsed() < Duration::from_secs(20) {
        w.run();
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::write(&page, FORM).unwrap();
    answer(&mut w, id, "claude", "Lakeside");
    w.finish();
    assert_eq!(w.file("calls").matches("click @e4").count(), 1, "{}", w.policies());
    // Pressed once, it is not pressed again without a look.
    assert_eq!(w.policies().matches("page.click not run: repeated call").count(), 1, "{}", w.policies());
}

#[test]
fn a_disabled_button_may_be_pressed_later_also_when_it_worked_on_the_page_before() {
    let [a, b] = opened();
    let next = || call("page.click", &[("element", "e4")]);
    let look = call("tabs.get", &[("tab", "b1"), ("what", "elements"), ("match", "x")]);
    let calls = [a, b, next(), look, next(), call("ask", &[("question", "Which city?")]), fill("e2 = Lakeside"), next(), next(), reply("Done.")];
    let (mut w, _) = start(&[], &calls, &["all"]);
    let page = w.web.h.0.join("page");
    let id = w.push("Fill in https://tea.example/ for me");
    let wait = |w: &mut World, done: &dyn Fn(&World) -> bool| {
        let t = Instant::now();
        while !done(w) && t.elapsed() < Duration::from_secs(20) {
            w.run();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    fs::write(w.web.h.0.join("then.click"), FORM.replace("[ref=e4]", "[disabled, ref=e4]")).unwrap();
    wait(&mut w, &|w| !w.hub.asks.list().is_empty());
    fs::write(&page, FORM).unwrap();
    answer(&mut w, id, "claude", "Lakeside");
    w.finish();
    assert_eq!(w.file("calls").matches("click @e4").count(), 2, "{}", w.policies());
    assert_eq!(w.policies().matches("page.click not run: repeated call").count(), 1, "{}", w.policies());
}

#[test]
fn what_only_the_user_can_say_is_not_worked_out_by_a_model() {
    let page = |labels: [&str; 2]| FORM.replace("Passport number", labels[0]).replace("City", labels[1]);
    let run = |values: &[(&str, bool, &str)], calls: &[String], labels: [&str; 2]| {
        let [a, b] = opened();
        let calls: Vec<String> = [a, b].into_iter().chain(calls.iter().cloned()).chain([reply("Done.")]).collect();
        let (mut w, _) = start(values, &calls, &["all"]);
        fs::write(w.web.h.0.join("page"), page(labels)).unwrap();
        let id = w.push("Fill in https://tea.example/ for me");
        if calls.iter().any(|c| c.contains("\"ask\"")) {
            answer(&mut w, id, "claude", "No");
        }
        w.finish();
        w.policies()
    };
    let visa = ["Do you need a visa to work in this country?", "Town"];
    let ask = call("ask", &[("question", "Do you need a visa?")]);
    // Guessed: held back. After the question, or from a value for exactly this: filled in.
    let p = run(&[("citizenship", false, "Freeland")], &[fill("e1 = No"), ask, fill("e1 = No")], visa);
    assert!(p.contains("page.fill not run: only the user can say this | ask asked the user | page.fill ask"), "{p}");
    let p = run(&[("visa_needed", false, "No")], &[fill("e1 = vault:visa_needed")], visa);
    assert!(p.contains("page.fill ask"), "{p}");
    for (key, label) in [("citizenship", visa[0]), ("willing_to_relocate", "Are you employed at present?"), ("current_salary", "Expected salary")] {
        let p = run(&[(key, false, "Yes")], &[fill(&format!("e1 = vault:{key}"))], [label, "Town"]);
        assert!(p.contains("page.fill not run: a saved value of another question"), "{key}: {p}");
    }
}

#[test]
fn a_choice_confirms_what_its_question_says() {
    let [a, b] = opened();
    let (mut w, _) = start(&[], &[a, b, fill("e2 = Riverton"), fill("e3 = yes"), reply("Done.")], &["all", "allow"]);
    let h = w.web.h.0.clone();
    fs::write(h.join("page"), FORM.replace("\"checkbox\"", "\"radio\"").replace("- checkbox", "- radio").replace("I declare that all is true", "Yes")).unwrap();
    fs::write(h.join("fields"), r#"[{"box":[2,1,1,1],"empty":false,"untaken":false},{"box":[3,1,1,1],"checked":true,"group":"I declare that all is true"}]"#).unwrap();
    w.push("Fill in https://tea.example/ for me");
    w.finish();
    assert!(w.file("windows").lines().count() == 2 && w.file("question.2").contains("This confirms in your name: “I declare that all is true: Yes”"), "{}", w.policies());
}

#[test]
fn a_password_is_never_asked_for() {
    let [a, b] = opened();
    let ask = |q: &str| call("ask", &[("question", q)]);
    let (mut w, _) = start(&[], &[a, b, ask("What is the password for the form?"), ask("Which user name?"), reply("Done.")], &[]);
    let h = w.web.h.0.clone();
    fs::write(h.join("page"), FORM.replace("Passport number", "Password")).unwrap();
    let id = w.push("Sign in at https://tea.example/ for me");
    answer(&mut w, id, "claude", "ada");
    w.finish();
    assert!(w.policies().contains("ask not run: asked for a password | ask asked the user"), "{}", w.policies());
}

#[test]
fn an_answer_about_a_visa_is_not_saved_for_the_next_country() {
    let [a, b] = opened();
    let calls = [a, b, call("ask", &[("question", "Do you need a visa?"), ("key", "visa_needed")]), fill("e1 = No"), reply("Done.")];
    let (mut w, ring) = start(&[], &calls, &["all"]);
    fs::write(w.web.h.0.join("page"), FORM.replace("Passport number", "Do you need a visa to work in this country?")).unwrap();
    let id = w.push("Fill in https://tea.example/ for me");
    answer(&mut w, id, "claude", "No");
    w.finish();
    assert!(w.policies().contains("page.fill ask") && ring.0.lock().unwrap().0.is_empty(), "{}", w.policies());
}
