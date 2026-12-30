//! Made-up logs only.

use std::fs;
use std::io::Write;
use std::path::Path;

use agentos_core::types::{Data, Outcome};
use serde_json::{Value, json};

use crate::actions::{Actions, offered};
use crate::claude;
use crate::claude_logs::{Logs, keeps_line};
use crate::guard::Guard;
use crate::record::Record;
use crate::tests::{Home, home};

fn said(who: &str, at: &str, content: Value) -> String {
    json!({"parentUuid": null, "isSidechain": false, "type": who, "message": {"role": who, "content": content}, "timestamp": at, "cwd": "/x/Garden", "someNewField": {"a": [1]}}).to_string()
}

fn write(h: &Path, name: &str, lines: &[String]) {
    let d = h.join(".claude/projects/-x-Garden");
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join(name), lines.join("\n") + "\n").unwrap();
}

fn actions(h: &Home) -> Actions {
    let mut a = Actions::new(Guard::new(&h.0, &[h.0.join("Documents")], &[]), &[]).unwrap();
    a.logs = Some(Logs { code: h.0.join(".claude/projects"), history: h.0.join("history.db") });
    a
}

fn call(a: &mut Actions, action: &str, args: &[(&str, &str)]) -> Outcome {
    a.run(action, &args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>()).shown
}

fn all(o: &Outcome) -> String {
    let rows = match &o.data {
        Some(Data::Rows(r)) => r.iter().map(|r| r.0.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" | ")).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    format!("{rows}\n{}\n{}\n{}", o.text.as_deref().unwrap_or(""), o.hint.as_deref().unwrap_or(""), o.error.as_deref().unwrap_or(""))
}

const T: &str = "2026-12-20T10:00:00.000Z";

#[test]
fn only_the_words_of_both_and_the_names_of_tools() {
    let h = home();
    write(&h.0, "a.jsonl", &[
        json!({"type": "ai-title", "aiTitle": "Water pump plan", "sessionId": "1"}).to_string(),
        said("user", T, json!("<system-reminder>HIDDEN1</system-reminder>Build a pump <ide_selection>HIDDEN2</ide_selection>for the garden")),
        said("assistant", T, json!([{"type": "thinking", "thinking": "HIDDEN3"}, {"type": "text", "text": "I take the blue pump."}, {"type": "tool_use", "name": "Bash", "input": {"command": "HIDDEN4"}}])),
        said("user", T, json!([{"type": "tool_result", "content": "HIDDEN5"}])),
        said("assistant", T, json!([{"type": "tool_use", "name": "Bash", "input": {}}, {"type": "tool_use", "name": "Read", "input": {}}])),
        said("assistant", T, json!([{"type": "text", "text": "The pump runs now, with 40 litres in a minute."}])),
        json!({"type": "user", "isMeta": true, "message": {"content": "HIDDEN6"}}).to_string(),
        json!({"type": "user", "isSidechain": true, "message": {"content": "HIDDEN7"}}).to_string(),
        json!({"type": "user", "isCompactSummary": true, "message": {"content": "HIDDEN8"}}).to_string(),
        json!({"type": "user", "origin": {"kind": "task-notification"}, "message": {"content": "HIDDEN9"}}).to_string(),
    ]);
    let mut a = actions(&h);
    let o = call(&mut a, "claude.find", &[("query", "pump litres")]);
    let t = all(&o);
    assert!(t.contains("h=j1 | title=Water pump plan | in=Claude Code | folder=/x/Garden/ | last=2026-12-20 Sun"), "{t}");
    assert!(t.contains("text=Claude: The pump runs now, with 40 litres in a minute."), "{t}");
    let o = call(&mut a, "claude.get", &[("session", "j1")]);
    let t = all(&o);
    assert!(!t.contains("HIDDEN"), "{t}");
    assert_eq!(o.text.unwrap(), "-- 2026-12-20 Sun --\nUser: Build a pump for the garden\nClaude: I take the blue pump.\nTools: Bash (2 times), Read\nClaude: The pump runs now, with 40 litres in a minute.");
    assert_eq!(call(&mut a, "claude.get", &[("session", "../../etc/passwd")]).error.as_deref(), Some("not_found"));
    assert_eq!(call(&mut a, "claude.find", &[("query", "zeppelin")]).error.as_deref(), Some("not_found"));
    // Links lead nowhere.
    fs::write(h.0.join("Private/x.jsonl"), said("user", T, json!("diary"))).unwrap();
    std::os::unix::fs::symlink(h.0.join("Private/x.jsonl"), h.0.join(".claude/projects/-x-Garden/l.jsonl")).unwrap();
    std::os::unix::fs::symlink(h.0.join("Private"), h.0.join(".claude/projects/link")).unwrap();
    assert_eq!(call(&mut a, "claude.find", &[("query", "diary")]).error.as_deref(), Some("not_found"));
}

/// Made-up keys in the forms of the real ones, put together here so that no scanner takes them for real.
fn keys() -> Vec<String> {
    let r = "Zq7Lm2Xv9Tb4Rk8Wn3Hd6Yc1Pf5";
    let mut v: Vec<String> = ["sk-ant-api03-", "sk-proj-", "ghp_", "github_pat_", "glpat-", "AIza", "xoxb-", "hf_", "rpa_", "npm_", "sk_live_"].iter().map(|p| format!("Use {p}{r} for it")).collect();
    v.extend([
        format!("AKIA{}", "QX7LMZV9TB4RK8WN"),
        format!("the header is Authorization: Bearer {}", "abcdefghijklmnopq"),
        format!("eyJ{r}.eyJ{r}.{r}"),
        r.to_string(),
        format!("curl https://api.example.org/v1?k={r}"),
        "deploy with wJalrXUtnFEMI/K7MDENG/bPxRfiCYzzKQ7EXAMPLE now".into(),
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into(),
        "postgres://admin:sunflower@db.example.org/main".into(),
        "My password is sunflower".into(),
        "password: sunflower".into(),
        "PASSWORD=sunflower".into(),
        "| Router password | sunflower |".into(),
        "use sunflower as the password for the router".into(),
        "sunflower is my wifi password".into(),
        "the passphrase \"blue horse over lake\"".into(),
        "Das Passwort ist sunflower".into(),
        "the password sunflower77 does not work".into(),
        "my PIN is 4821".into(),
        "API key: sunflower".into(),
        "the verification code is 482913".into(),
        "token = sunflower".into(),
        "client_secret: sunflower".into(),
        "{\"access_token\": \"sunflower-sunflower\"}".into(),
    ]);
    v
}

#[test]
fn lines_with_keys_are_left_out() {
    for k in keys() {
        assert!(!keeps_line(&k), "not caught: {k}");
    }
    for fine in [
        "Fixed the password prompt.",
        "The pump runs now, with 40 litres in a minute.",
        "See crates/agentd/src/claude_logs.rs, line 120, and https://example.org/Garden/2026/plan-for-the-pump.html",
        "The model Qwen4-35B-A3B-Q4_K_M needs 3 GB; 1,000 tokens take 7 s.",
        "Commit 9ab46a9 is pushed to fedora-dev-host.",
        "The meeting is on 2026-12-25 at 10:00.",
    ] {
        assert!(keeps_line(fine), "wrong alarm: {fine}");
    }
}

#[test]
fn no_key_comes_out_by_any_way() {
    let h = home();
    let mut lines = vec![];
    for (i, k) in keys().iter().enumerate() {
        // As the first line (it becomes the title), in the middle, and in an answer.
        let mut one = vec![said("user", T, json!(format!("{k}\nmarker{i} plan"))), said("assistant", T, json!([{"type": "text", "text": format!("marker{i} ok\n{k}\nmarker{i} end")}, {"type": "tool_use", "name": k}]))];
        one.push(json!({"type": "ai-title", "aiTitle": k}).to_string());
        write(&h.0, &format!("k{i}.jsonl"), &one);
        lines.push(k.clone());
    }
    write(&h.0, "block.jsonl", &[said("user", T, json!("markerb here\n-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNz\nc2h0ZXN0\n-----END OPENSSH PRIVATE KEY-----\nmarkerb after\nThe password:\n\nsunflower\nmarkerb last\nAPI key:\n```\nsunflower\n```"))]);
    let mut a = actions(&h);
    let mut seen = String::new();
    for q in (0..lines.len()).map(|i| format!("marker{i}")).chain(["markerb".into(), "sunflower".into(), "password".into(), String::new()]) {
        for since in ["any", "week"] {
            seen += &all(&call(&mut a, "claude.find", &[("query", &q), ("since", since)]));
        }
    }
    for n in 1..=lines.len() + 1 {
        for m in ["", "marker", "sunflower", "password"] {
            seen += &all(&call(&mut a, "claude.get", &[("session", &format!("j{n}")), ("match", m)]));
        }
    }
    assert!(seen.contains("it may stand in one of those: say so"));
    assert!(seen.contains("markerb last") && seen.contains("marker3 end") && seen.contains("[left out: looks like a key or a password]"));
    for bad in ["sunflower", "Zq7Lm", "QX7LM", "b3Blb", "c2h0Z", "abcdefghijk", "wJalr", "9f86d", "blue horse", "4821", "482913"] {
        let l = seen.lines().find(|l| l.contains(bad));
        assert_eq!(l, None, "{bad} came out");
    }
}

#[test]
fn broken_lines_are_skipped_and_said() {
    let h = home();
    let d = h.0.join(".claude/projects/-x-Garden");
    fs::create_dir_all(&d).unwrap();
    let mut f = fs::File::create(d.join("b.jsonl")).unwrap();
    writeln!(f, "{}", said("user", T, json!("Paint the fence"))).unwrap();
    f.write_all(b"{\"type\":\"user\",\"mess\n\xff\xfe\x00\nnull\n[1]\n\n{\"type\":7}\n{\"type\":\"assistant\"}\n{\"type\":\"assistant\",\"message\":{\"content\":null}}\n").unwrap();
    f.write_all(format!("{}\n", said("user", T, json!([{"type": "tool_result", "content": "x".repeat(5_000_000)}]))).as_bytes()).unwrap();
    writeln!(f, "{}", said("assistant", T, json!([{"type": "text", "text": "The fence is green."}]))).unwrap();
    f.write_all(b"{\"type\":\"assistant\",\"message\":{\"cont").unwrap();
    let mut a = actions(&h);
    let o = call(&mut a, "claude.find", &[("query", "fence")]);
    // Five lines are no entry and one is too long; the last one is still being written.
    assert!(all(&o).contains("6 lines of the logs could not be read"), "{}", all(&o));
    let t = all(&call(&mut a, "claude.get", &[("session", "j1")]));
    assert!(t.contains("User: Paint the fence\nClaude: The fence is green.") && t.contains("6 lines of this log"), "{t}");
    // Nothing there at all.
    a.logs = Some(Logs { code: "/nowhere".into(), history: "/nowhere/h.db".into() });
    assert_eq!(call(&mut a, "claude.find", &[]).error.as_deref(), Some("not_found"));
}

#[test]
fn a_long_session_is_read_in_parts() {
    let h = home();
    let mut l = vec![said("user", T, json!("Write the long story"))];
    l.extend((1..=300).map(|i| said("assistant", T, json!([{"type": "text", "text": format!("Chapter {i}{}", if i % 100 == 50 { " with the owl" } else { "" })}]))));
    write(&h.0, "s.jsonl", &l);
    let mut a = actions(&h);
    call(&mut a, "claude.find", &[]);
    let o = call(&mut a, "claude.get", &[("session", "j1")]);
    let t = o.text.clone().unwrap();
    assert!(t.contains("User: Write the long story") && t.contains("Chapter 300") && t.contains("[lines 9 to 260 are not shown]") && !t.contains("Chapter 100"), "{t}");
    let o = call(&mut a, "claude.get", &[("session", "j1"), ("match", "owl")]);
    assert!(o.text.as_deref().unwrap().contains("Chapter 50 with the owl") && all(&o).contains("also in line 152, 252"), "{}", all(&o));
    let o = call(&mut a, "claude.get", &[("session", "j1"), ("match", "owl"), ("start", "152")]);
    assert!(o.text.unwrap().contains("Chapter 150 with the owl"));
    let o = call(&mut a, "claude.get", &[("session", "j1"), ("start", "100")]);
    assert_eq!((o.text.unwrap().lines().count(), o.more), (50, Some(153)));
}

#[test]
fn older_sessions_come_when_the_week_has_none() {
    let h = home();
    write(&h.0, "old.jsonl", &[said("user", T, json!("Why is the photo import slow?"))]);
    write(&h.0, "new.jsonl", &[said("user", T, json!("Send the photo"))]);
    fs::File::options().write(true).open(h.0.join(".claude/projects/-x-Garden/old.jsonl")).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400)).unwrap();
    let mut a = actions(&h);
    let t = all(&call(&mut a, "claude.find", &[("query", "photo import"), ("since", "week")]));
    assert!(t.contains("title=Why is") && !t.contains("Send") && t.contains("older sessions were searched too"), "{t}");
    let t = all(&call(&mut a, "claude.find", &[("query", "photo"), ("since", "week")]));
    assert!(t.contains("Send") && !t.contains("Why is") && !t.contains("older sessions"), "{t}");
    let t = all(&call(&mut a, "claude.find", &[("since", "week")]));
    assert!(t.contains("Send") && !t.contains("Why is"), "{t}");
}

#[test]
fn requests_of_claude_in_agentos_only() {
    let h = home();
    let r = Record::open(&h.0.join("history.db")).unwrap();
    let c = rusqlite::Connection::open(h.0.join("history.db")).unwrap();
    c.execute_batch(
        "insert into setups values (1, 0, 'x');
         insert into requests (id, setup_id, started_ms, request, answer, end_kind, teacher) values (1, 1, 1766000000000, 'Offer for Falk', 'The offer is saved.', 'reply', 'claude'), (2, 1, 1766000000000, 'Offer by the local one', 'LOCAL', 'reply', null), (3, 1, 1766000000000, 'Offer three', null, 'cancelled', 'claude');
         insert into turns (id, request_id, n, started_ms, body) values (1, 1, 1, 0, 'HIDDEN');
         insert into calls (id, turn_id, started_ms, action, args, args_used, result_shown) values (1, 1, 0, 'files.read', 'HIDDEN', 'HIDDEN', 'HIDDEN'), (2, 1, 0, 'ask', '', '', ''), (3, 1, 0, 'reply', '', '', '');
         insert into questions (request_id, call_id, t_ms, text, options, answer) values (1, 2, 0, 'Which price?', '', '2,340');",
    )
    .unwrap();
    drop(r);
    let mut a = actions(&h);
    let t = all(&call(&mut a, "claude.find", &[("query", "offer")]));
    assert!(t.contains("title=Offer for Falk | in=AgentOS") && t.contains("Offer three") && !t.contains("local one") && !t.contains("LOCAL"), "{t}");
    let n = t.lines().find(|l| l.contains("Falk")).and_then(|l| l.split(['=', ' ']).nth(1)).unwrap().to_string();
    let t = all(&call(&mut a, "claude.get", &[("session", &n)]));
    assert!(t.contains("User: Offer for Falk\nTools: files.read\nClaude: Which price?\nUser: 2,340\nClaude: The offer is saved.") && !t.contains("HIDDEN"), "{t}");
}

#[test]
fn off_without_the_setting_and_never_for_claude() {
    let on = |logs| offered(crate::actions::Has { logs, ..Default::default() });
    assert!(!on(false).iter().any(|a| a.starts_with("claude.")));
    assert_eq!(on(true).len(), on(false).len() + 2);
    assert!(!claude::MAY.iter().any(|a| a.starts_with("claude.")));
    assert!(claude::private("claude.find") && claude::private("claude.get"));
    let h = home();
    write(&h.0, "a.jsonl", &[said("user", T, json!("Paint the fence"))]);
    let mut a = actions(&h);
    a.logs = None;
    assert_eq!(call(&mut a, "claude.find", &[("query", "fence")]).error.as_deref(), Some("unavailable"));
}

/// Run alone, with `--ignored`, under a memory limit: 100 MB in one session and 100 MB in 100 others.
#[test]
#[ignore]
fn a_hundred_megabytes() {
    let h = home();
    let d = h.0.join(".claude/projects/-x-Big");
    fs::create_dir_all(&d).unwrap();
    let text = said("assistant", T, json!([{"type": "text", "text": "The pump and the fence stand in the garden of the house. ".repeat(18)}]));
    let result = said("user", T, json!([{"type": "tool_result", "content": "y".repeat(100_000)}]));
    let fill = |name: &str, mb: usize| {
        let mut f = std::io::BufWriter::new(fs::File::create(d.join(name)).unwrap());
        let mut n = 0;
        writeln!(f, "{}", said("user", T, json!("A big one"))).unwrap();
        while n < mb * 1_000_000 {
            for l in [&text, &result, &text] {
                writeln!(f, "{l}").unwrap();
                n += l.len();
            }
        }
        writeln!(f, "{}", said("assistant", T, json!([{"type": "text", "text": "The zebra is at the end."}]))).unwrap();
    };
    // Only words, nothing that is skipped.
    let mut f = std::io::BufWriter::new(fs::File::create(d.join("words.jsonl")).unwrap());
    (0..100_000_000 / text.len()).for_each(|_| writeln!(f, "{text}").unwrap());
    drop(f);
    fill("one.jsonl", 100);
    (0..100).for_each(|i| fill(&format!("s{i}.jsonl"), 1));
    let peak = || fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap().split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024;
    fs::write("/proc/self/clear_refs", "5").unwrap();
    let (before, mut a) = (peak(), actions(&h));
    let t = std::time::Instant::now();
    let o = call(&mut a, "claude.find", &[("query", "zebra")]);
    println!("find {:?}, {} rows, {} MB more", t.elapsed(), all(&o).lines().filter(|l| l.contains("h=j")).count(), peak() - before);
    let t = std::time::Instant::now();
    call(&mut a, "claude.find", &[("query", "fence")]);
    println!("find fence {:?}", t.elapsed());
    let t = std::time::Instant::now();
    for n in 1..=3 {
        assert!(call(&mut a, "claude.get", &[("session", &format!("j{n}")), ("match", "zebra")]).text.is_some());
    }
    println!("3 get {:?}, {} MB more", t.elapsed(), peak() - before);
    assert!(peak() - before < 60);
}
