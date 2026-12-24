//! Path guard and read actions, on made-up files in a temporary folder.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use agentos_core::types::{Data, Outcome};

use crate::actions::Actions;
use crate::guard::{Guard, Refused};

static N: AtomicU32 = AtomicU32::new(0);

pub struct Home(pub PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// home/{Documents,Downloads} allowed; home/Private, home/.ssh and Documents/.git are not.
pub fn home() -> Home {
    let h = std::env::temp_dir().join(format!("agentd-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    for d in ["Documents/sub", "Documents/.git", "Downloads", "Private", ".ssh"] {
        fs::create_dir_all(h.join(d)).unwrap();
    }
    for (f, t) in [
        ("Documents/a.txt", "one\nTwo\nthree\n"),
        ("Documents/sub/report q4.md", "hello"),
        ("Documents/.git/config", "x"),
        ("Documents/runpod-keys.local.md", "k"),
        ("Documents/notes.txt", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc"),
        ("Downloads/big.bin", "\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"),
        ("Private/diary.txt", "private"),
        (".ssh/id_rsa", "key"),
    ] {
        fs::write(h.join(f), t).unwrap();
    }
    Home(h)
}

pub fn guard(h: &Path) -> Guard {
    Guard::new(h, &[h.join("Documents"), h.join("Downloads")], &["tax".into()])
}

fn acts(h: &Path) -> Actions {
    Actions::new(guard(h), &["target".into()]).unwrap()
}

fn call(a: &mut Actions, action: &str, args: &[(&str, &str)]) -> Outcome {
    a.run(action, &args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>()).shown
}

fn paths(o: &Outcome) -> Vec<String> {
    match &o.data {
        Some(Data::Rows(r)) => r.iter().map(|r| r.get("path").unwrap().to_string()).collect(),
        _ => vec![],
    }
}

#[test]
fn dotdot_cannot_leave() {
    let h = home();
    let g = guard(&h.0);
    for p in ["~/Documents/../Private/diary.txt", "~/Documents/sub/../../.ssh/id_rsa", "/etc/passwd", "~/Documents/../../../../../../etc/passwd", "~/Private/diary.txt", "~/Private/none.txt", "~"] {
        assert_eq!(g.check(&g.expand(p)), Err(Refused::Outside), "{p}");
    }
    assert!(g.check(&g.expand("~/Documents/sub/../a.txt")).is_ok());
}

#[test]
fn similar_folder_name_is_outside() {
    let h = home();
    fs::create_dir_all(h.0.join("Documents-old")).unwrap();
    fs::write(h.0.join("Documents-old/x.txt"), "x").unwrap();
    let g = guard(&h.0);
    assert_eq!(g.check(&g.expand("~/Documents-old/x.txt")), Err(Refused::Outside));
}

#[test]
fn symlinks_cannot_leave() {
    let h = home();
    symlink(h.0.join("Private/diary.txt"), h.0.join("Documents/link.txt")).unwrap();
    symlink(h.0.join("Private"), h.0.join("Documents/linkdir")).unwrap();
    symlink(h.0.join("Documents/runpod-keys.local.md"), h.0.join("Documents/harmless.txt")).unwrap();
    let g = guard(&h.0);
    assert_eq!(g.open(&g.expand("~/Documents/link.txt")).err(), Some(Refused::Outside));
    assert_eq!(g.open(&g.expand("~/Documents/linkdir/diary.txt")).err(), Some(Refused::Outside));
    assert_eq!(g.open(&g.expand("~/Documents/harmless.txt")).err(), Some(Refused::Secret));
    let mut a = acts(&h.0);
    let all = paths(&call(&mut a, "files.find", &[("query", "diary")]));
    assert!(all.is_empty(), "{all:?}");
}

#[test]
fn swapped_file_is_refused() {
    // The file becomes a symlink to a private file again and again while it is read.
    let h = home();
    let (g, p) = (guard(&h.0), h.0.join("Documents/swap.txt"));
    let (stop, private) = (std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)), h.0.join("Private/diary.txt"));
    let (s2, p2) = (stop.clone(), p.clone());
    let t = std::thread::spawn(move || {
        while !s2.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&p2);
            let _ = fs::write(&p2, "ok");
            let _ = fs::remove_file(&p2);
            let _ = symlink(&private, &p2);
        }
    });
    let mut opened = 0;
    for _ in 0..20_000 {
        if let Ok((mut f, _)) = g.open(&p) {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut f, &mut s).unwrap();
            assert_ne!(s, "private");
            opened += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    t.join().unwrap();
    assert!(opened > 0, "the race never let a good file through");
}

#[test]
fn secrets_are_refused_and_not_listed() {
    let h = home();
    fs::write(h.0.join("Documents/Tax 2025.txt"), "x").unwrap();
    let mut a = acts(&h.0);
    for f in ["~/Documents/runpod-keys.local.md", "~/Documents/.git/config", "~/Documents/notes.txt", "~/Documents/Tax 2025.txt", "~/.ssh/id_rsa"] {
        let o = call(&mut a, "files.read", &[("file", f)]);
        assert_eq!(o.error.as_deref(), Some("blocked"), "{f}");
        assert!(o.text.is_none() && !o.hint.unwrap().contains("shell.run"));
    }
    let seen = paths(&call(&mut a, "files.find", &[("query", "*"), ("folder", "~/Documents")]));
    assert!(!seen.iter().any(|p| p.contains("keys") || p.contains(".git") || p.contains("Tax")), "{seen:?}");
}

#[test]
fn named_pipe_does_not_hang() {
    let h = home();
    let p = h.0.join("Documents/pipe");
    assert!(std::process::Command::new("mkfifo").arg(&p).status().unwrap().success());
    assert_eq!(call(&mut acts(&h.0), "files.read", &[("file", "~/Documents/pipe")]).error.as_deref(), Some("not_found"));
}

#[test]
fn find_get_read() {
    let h = home();
    let mut a = acts(&h.0);
    let o = call(&mut a, "files.find", &[("query", "Report q4")]);
    assert_eq!(paths(&o), ["~/Documents/sub/report q4.md"]);
    assert_eq!(call(&mut a, "files.read", &[("file", "f1")]).text.as_deref(), Some("hello"));
    assert_eq!(call(&mut a, "files.read", &[("file", "~/Documents/a.txt"), ("match", "two")]).text.as_deref(), Some("Two"));
    let o = call(&mut a, "files.read", &[("file", "~/Documents/a.txt"), ("start", "2"), ("limit", "1")]);
    assert_eq!((o.text.as_deref(), o.more), (Some("Two"), Some(1)));
    assert_eq!(call(&mut a, "files.read", &[("file", "~/Downloads/big.bin")]).error.as_deref(), Some("invalid_arg"));
    // Everything in the home folder = the allowed folders; sizes are of the whole folder.
    assert_eq!(paths(&call(&mut a, "files.find", &[("folder", "~"), ("sort", "name")])), ["~/Documents/", "~/Downloads/"]);
    assert_eq!(paths(&call(&mut a, "files.find", &[("folder", "~/Downloads"), ("sort", "size")])), ["~/Downloads/big.bin"]);
    assert_eq!(call(&mut a, "files.find", &[("query", "zzz")]).error.as_deref(), Some("not_found"));
}

#[test]
fn system_and_processes() {
    let h = home();
    let mut a = acts(&h.0);
    for w in ["os", "cpu", "memory", "disk", "network", "uptime", "time"] {
        let o = call(&mut a, "system.get", &[("what", w)]);
        assert!(o.ok && matches!(&o.data, Some(Data::Rows(r)) if !r.is_empty() && !r[0].0.is_empty()), "{w}: {o:?}");
    }
    assert_eq!(call(&mut a, "system.get", &[("what", "updates")]).error.as_deref(), Some("unavailable"));
    assert!(call(&mut a, "processes.find", &[("sort", "memory")]).ok);
}

#[test]
fn record_keeps_everything_and_is_private() {
    use agentos_core::stream::Turn;
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    let db = h.0.join("data/history.db");
    let r = crate::record::Record::open(&db).unwrap();
    let s = r.setup("model a").unwrap();
    assert_eq!((r.setup("model a").unwrap(), r.setup("model b").unwrap() != s), (s, true));
    let q = r.request(s, "find it", None, "agentos").unwrap();
    r.input(q, "STATE", "[]").unwrap();
    let body = "{\"messages\":[\"é \\n\"]}";
    let t = r.turn(q, 1, body).unwrap();
    r.turn_end(t, &Turn { raw: "data: x".into(), reasoning: "hm".into(), ..Default::default() }, "<call>", None).unwrap();
    let c = r.call(t, "files.find", "{}", "{\"query\":\"*\"}").unwrap();
    r.call_end(c, "allow", "short", "long").unwrap();
    assert!(!r.rate(q, "good", "").unwrap(), "not finished yet");
    r.end(q, "reply", "here", None).unwrap();
    assert!(r.rate(q, "wrong", "it was in Documents").unwrap());
    let open = r.request(s, "never finished", Some(q), "agentos").unwrap();
    drop(r);
    assert_eq!(fs::metadata(&db).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(h.0.join("data")).unwrap().permissions().mode() & 0o777, 0o700);
    // After a restart everything is there, and the open request is marked. It was an answer, so it is not offered again.
    let mut r = crate::record::Record::open(&db).unwrap();
    assert!(r.lost().is_empty());
    let db = rusqlite::Connection::open(&db).unwrap();
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(one("select body from turns"), body);
    assert_eq!(one("select args || args_used || result_shown || result_full from calls"), "{}{\"query\":\"*\"}shortlong");
    assert_eq!(one("select thinking || raw_reply from turns"), "hmdata: x");
    assert_eq!(one(&format!("select end_kind from requests where id={open}")), "interrupted");
    assert_eq!(one(&format!("select rating || rating_note from requests where id={q}")), "wrongit was in Documents");
}

#[test]
fn a_record_from_before_the_queue_still_opens() {
    let h = home();
    let db = h.0.join("old.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "create table setups (id integer primary key, first_used integer not null, text text not null unique);
             create table requests (id integer primary key, setup_id integer not null references setups(id), started_ms integer not null, ended_ms integer,
               continues integer references requests(id), request text not null, state text, tools text,
               end_kind text, answer text, error text, rating text, rating_note text, rated_ms integer);
             insert into setups values (1, 0, 'old'); insert into requests (setup_id, started_ms, request, end_kind) values (1, 0, 'kept', 'reply');",
        )
        .unwrap();
    for _ in 0..2 {
        let r = crate::record::Record::open(&db).unwrap();
        let q = r.request(1, "new", None, "python3").unwrap();
        r.run(q).unwrap();
    }
    let got: String = rusqlite::Connection::open(&db).unwrap().query_row("select group_concat(request || ifnull(program, '-') || (run_ms is not null)) from requests", [], |r| r.get(0)).unwrap();
    assert_eq!(got, "kept-0,newpython31,newpython31");
}

#[test]
fn lost_requests_of_the_window_are_offered_once() {
    let h = home();
    let db = h.0.join("lost.db");
    let r = crate::record::Record::open(&db).unwrap();
    let s = r.setup("m").unwrap();
    let id = r.request(s, "find it", None, crate::WINDOW).unwrap();
    r.request(s, "a test", None, "python3").unwrap();
    drop(r);
    let mut r = crate::record::Record::open(&db).unwrap();
    assert_eq!((r.lost(), r.lost()), (vec![(id, "find it".to_string())], vec![]));
    drop(r);
    assert!(crate::record::Record::open(&db).unwrap().lost().is_empty());
}

#[test]
fn memory_is_checked_only_when_asked() {
    let c = |s: &str| serde_saphyr::from_str::<crate::config::Config>(&format!("{{server: a, model: b, folders: []{s}}}")).unwrap();
    assert_eq!(crate::llama::no_room(&c("")), None);
    assert_eq!(crate::llama::no_room(&c(", needs_ram_mib: 1")), None);
    assert!(crate::llama::no_room(&c(", needs_ram_mib: 99999999")).unwrap().starts_with("The main memory has"));
}

#[test]
fn a_type_or_a_ranking_looks_into_subfolders() {
    let h = home();
    fs::write(h.0.join("Documents/sub/photo.PNG"), "x".repeat(100)).unwrap();
    let mut a = acts(&h.0);
    assert_eq!(paths(&call(&mut a, "files.find", &[("query", "*"), ("folder", "~/Documents"), ("type", "image")])), ["~/Documents/sub/photo.PNG"]);
    assert_eq!(paths(&call(&mut a, "files.find", &[("query", "*"), ("sort", "size"), ("limit", "1")])), ["~/Documents/sub/photo.PNG"]);
    // Plain "everything" stays one level.
    assert!(!paths(&call(&mut a, "files.find", &[("query", "*"), ("folder", "~/Documents")])).iter().any(|p| p.contains("photo")));
}

#[test]
fn a_blocked_file_is_called_blocked_not_missing() {
    let h = home();
    let mut a = acts(&h.0);
    assert_eq!(call(&mut a, "files.find", &[("query", "runpod-keys")]).error.as_deref(), Some("blocked"));
    assert_eq!(call(&mut a, "files.find", &[("query", "diary")]).error.as_deref(), Some("not_found"), "nothing about places outside");
}

#[test]
fn without_a_sort_the_nearest_files_come_first() {
    let h = home();
    fs::create_dir_all(h.0.join("Documents/proj/assets")).unwrap();
    fs::write(h.0.join("Documents/old.png"), "x").unwrap();
    let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    fs::File::options().write(true).open(h.0.join("Documents/old.png")).unwrap().set_modified(old).unwrap();
    fs::write(h.0.join("Documents/proj/assets/new.png"), "x").unwrap();
    let mut a = acts(&h.0);
    let p = paths(&call(&mut a, "files.find", &[("query", "*"), ("type", "image")]));
    assert_eq!(p, ["~/Documents/old.png", "~/Documents/proj/assets/new.png"]);
    let p = paths(&call(&mut a, "files.find", &[("query", "*"), ("type", "image"), ("sort", "modified")]));
    assert_eq!(p[0], "~/Documents/proj/assets/new.png");
}
