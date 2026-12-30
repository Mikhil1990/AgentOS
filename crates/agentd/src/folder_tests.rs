//! Folders by asking (D90): what may be asked for, how long a yes holds, and how many windows it takes.
//! A script stands in for the question window.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::mpsc::channel;

use crate::actions::Actions;
use crate::agent::ask_tests::{World, world};
use crate::aside::{News, Reads, Work};
use crate::guard::{Guard, Wish};
use crate::tests::{changes::args, guard, home};

fn made(h: &Path) -> std::path::PathBuf {
    for d in ["Music/old", "Work", "my passwords", ".config/x"] {
        fs::create_dir_all(h.join(d)).unwrap();
    }
    for f in ["Music/song.txt", "Music/old/a.txt", "Work/w.txt", "my passwords/p.txt", ".config/x/y"] {
        fs::write(h.join(f), "x").unwrap();
    }
    h.canonicalize().unwrap()
}

#[test]
fn only_plain_folders_in_the_home_folder_can_be_asked_for() {
    let h = home();
    let r = made(&h.0);
    symlink(r.join("Music"), r.join("link")).unwrap();
    symlink(r.join(".config/x"), r.join("Music/hidden")).unwrap();
    symlink(r.join("Work/w.txt"), r.join("Music/w")).unwrap();
    let g = guard(&h.0);
    let read = |p: &str| g.wish(&g.expand(p), false).map(|w| g.shown(&w.folder, true));
    let change = |p: &str| g.wish(&g.expand(p), true).map(|w| g.shown(&w.folder, true));
    let music = Some("~/Music/".to_string());
    assert_eq!((read("~/Music"), read("~/Music/song.txt"), read("~/Music/old/a.txt")), (music.clone(), music.clone(), Some("~/Music/old/".into())));
    // A new file, also in a folder that is not there yet. A folder is changed in the one above it.
    assert_eq!((change("~/Music/new.txt"), change("~/Music/no/where/x"), change("~/Music/old")), (music.clone(), music.clone(), music));
    for p in ["~", "~/", "/", "/etc", "/etc/passwd", "/tmp/x", "~/..", "~/Music/..", "~/Music/../Work/w.txt", "~/Documents/../Music/song.txt", "~/.config/x/y", "~/.ssh/id_rsa", "~/my passwords/p.txt", "~/my passwords", "~/Music/.x", "~/Music/key.pem", "~/link/song.txt", "~/link", "~/Music/hidden/y"] {
        assert_eq!((read(p), change(p)), (None, None), "{p}");
    }
    // A link to a file is not read through, and a guessed name opens no window.
    assert_eq!((read("~/Music/w"), read("~/Music/none.txt")), (None, None));
    // The change folder of a file right in the home folder would be the home folder.
    assert_eq!((change("~/x.txt"), change("~/Music")), (None, None));
    for f in ["", ".config", "my passwords", "link", "Music/song.txt", "none"] {
        assert!(g.allow(&Wish { folder: r.join(f), change: true }).is_err(), "{f}");
    }
    assert!(g.allow(&Wish { folder: "/etc".into(), change: false }).is_err());
    assert_eq!((g.roots().len(), g.change_roots().len()), (2, 0));
}

#[test]
fn a_yes_holds_after_a_restart_and_remove_works_at_once() {
    let h = home();
    let r = made(&h.0);
    let file = r.join(".config/agentos/folders.yaml");
    let start = || {
        let g = guard(&h.0);
        g.allow_changes(&[r.join("Documents/sub")]).unwrap();
        g.keep_in(&file).map(|_| g)
    };
    let g = start().unwrap();
    let copy = g.clone();
    assert!(copy.check(&r.join("Music/song.txt")).is_err());
    g.allow(&Wish { folder: r.join("Music"), change: true }).unwrap();
    g.allow(&Wish { folder: r.join("Work"), change: false }).unwrap();
    assert!(copy.check(&r.join("Music/song.txt")).is_ok() && copy.place(&r.join("Music/n"), true).is_ok());
    assert!(copy.place(&r.join("Work/n"), true).is_err(), "a yes to reading is no yes to changes");
    let g = start().unwrap();
    assert!(g.place(&r.join("Music/n"), true).is_ok() && g.check(&r.join("Work/w.txt")).is_ok());
    // Changes only, then reading: with it goes what may be changed.
    let copy = g.clone();
    assert!(g.remove(&r.join("Music"), true).unwrap() && !g.remove(&r.join("Music"), true).unwrap());
    assert!(copy.place(&r.join("Music/n"), true).is_err() && copy.check(&r.join("Music/song.txt")).is_ok());
    // Also one of the settings, and it does not come back.
    assert!(g.remove(&r.join("Documents"), false).unwrap());
    assert!(copy.change_roots().is_empty() && copy.check(&r.join("Documents/sub/report q4.md")).is_err());
    let g = start().unwrap();
    assert!(g.change_roots().is_empty() && !g.roots().contains(&r.join("Documents")) && g.roots().contains(&r.join("Work")));
    // Allowed again for reading: the folder for changes in it stays away.
    g.allow(&Wish { folder: r.join("Documents"), change: false }).unwrap();
    let g = start().unwrap();
    assert!(g.check(&r.join("Documents/sub/report q4.md")).is_ok() && g.change_roots().is_empty());
}

#[test]
fn a_file_that_was_tampered_with_gives_nothing() {
    let h = home();
    let r = made(&h.0);
    let file = r.join("folders.yaml");
    let q = |p: &str| r.join(p).display().to_string();
    symlink(r.join("Work"), r.join("other")).unwrap();
    fs::write(&file, format!("read: [\"/etc\", {:?}, {:?}, {:?}, {:?}]\nchange: [\"/\", {:?}]\n", q(""), q(".ssh"), q("other"), q("Documents/../Work"), q("Music"))).unwrap();
    let g = guard(&h.0);
    g.keep_in(&file).unwrap();
    assert_eq!((g.roots().len(), g.change_roots().len()), (2, 0), "{:?}", g.roots());
    // One that cannot be read may have held what was removed: nothing is allowed until the user says so.
    fs::write(&file, "read: [").unwrap();
    let g = guard(&h.0);
    assert!(g.keep_in(&file).is_err() && g.roots().is_empty());
    g.allow(&Wish { folder: r.join("Documents"), change: false }).unwrap();
    let g: Guard = guard(&h.0);
    g.keep_in(&file).unwrap();
    assert_eq!(g.roots(), [r.join("Documents")]);
}

/// Runs one call as a request does it: what the model gets, the policy, and the windows that opened.
fn run(w: &World, say: &str, action: &str, v: &[(&str, &str)], no_folder: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> (String, &'static str, usize) {
    let h = &w.web.h.0;
    let _ = fs::remove_file(h.join("windows"));
    fs::write(h.join("say"), format!("{say}\n")).unwrap();
    let id = w.hub.record.lock().unwrap().request(1, "a test", "agentos").unwrap();
    let work = Work { request: id, call: None, action: action.into(), args: args(v), text: "a test".into(), words: "a test".into(), program: "agentos".into(), cancel: Default::default(), actions: w.web.a.twin().unwrap(), reads: Reads::default(), no_folder: no_folder.clone(), sent: None, free: None, pressed: Default::default(), all: None, part: false };
    let (out, news) = channel();
    w.hub.start(work, out);
    let done = news.iter().find_map(|n| if let News::Done(d) = n { Some(d) } else { None }).unwrap().ok().unwrap();
    (done.shown.error.unwrap_or_default(), done.policy, w.file("windows").lines().count())
}

#[test]
fn a_change_in_a_new_folder_takes_two_windows() {
    let w = world("", &[]);
    let (h, new) = (w.web.h.0.clone(), Default::default);
    made(&h);
    let create = |say: &str, p: &str, no: &_| run(&w, say, "files.create", &[("path", p), ("content", "hi")], no);
    let no = new();
    assert_eq!(create("deny", "~/Music/new.txt", &no), ("denied".into(), "ask: no to the folder", 1));
    // After a no, this request asks for no folder at all; the next one may.
    assert_eq!(create("allow", "~/Work/new.txt", &no), ("blocked".into(), "blocked: outside the allowed folders", 0));
    assert_eq!(run(&w, "allow", "files.read", &[("file", "~/Work/w.txt")], &new()), (String::new(), "ask: yes to the folder", 1));
    assert!(!h.join("Music/new.txt").exists());
    assert_eq!(create("allow", "~/Music/new.txt", &new()), (String::new(), "ask: yes", 2));
    assert_eq!(fs::read_to_string(h.join("Music/new.txt")).unwrap(), "hi");
    // From now on only the change itself asks.
    assert_eq!(create("allow", "~/Music/old/n.txt", &new()), (String::new(), "ask: yes", 1));
    // Reading was allowed in Work, not changing. Never: a secret, the home folder.
    assert_eq!(create("allow", "~/Work/new.txt", &new()), (String::new(), "ask: yes", 2));
    assert_eq!(create("allow", "~/.config/x/n", &new()).2, 0);
    assert_eq!(create("allow", "~/n.txt", &new()).2, 0);
    // The question is written down whole, and so is the answer.
    assert_eq!(w.one("select group_concat(kind, ', ') from events where kind like 'folder%'"), "folder asked: change, folder denied: change, folder asked: read, folder allowed: read, folder asked: change, folder allowed: change, folder asked: change, folder allowed: change");
    assert!(w.one("select detail from events where kind = 'folder asked: change'").starts_with("Q\tAllow this folder?"));
    // Taken away again: the folder is asked for first.
    w.web.a.guard.remove(&h.canonicalize().unwrap().join("Music"), false).unwrap();
    assert_eq!(create("deny", "~/Music/late.txt", &new()).2, 1);
}

#[test]
fn a_reading_call_knows_when_it_needs_a_folder() {
    let h = home();
    made(&h.0);
    let a = Actions::new(guard(&h.0), &[]).unwrap();
    let want = |k: &str, v: &str| a.wanted(&args(&[(k, v)])).is_some();
    assert!(want("folder", "~/Music") && want("file", "~/Music/song.txt"));
    assert!(!want("folder", "~") && !want("folder", "~/Documents") && !want("query", "~/Music") && !want("file", "/etc/passwd"));
}

#[test]
fn a_place_that_the_request_names_is_not_called_missing() {
    let h = home();
    made(&h.0);
    let a = Actions::new(guard(&h.0), &[]).unwrap();
    let named = |t: &str| a.named(t, "").map(|n| n.1).unwrap_or_default();
    for t in ["What does ~/Work/w.txt say?", "Read '~/Work/w.txt'.", "Read ~/Work/w.txt, please"] {
        assert!(named(t).starts_with("The request names ~/Work/w.txt,"), "{t}: {}", named(t));
    }
    assert!(named("What is in ~/Music?").contains("names ~/Music/,"));
    for t in ["What is in my Music folder?", "what is in my music folder", "Rename song.txt in Music to x"] {
        assert!(named(t).contains("folder=~/Music/;"), "{t}");
    }
    // Looked for by its name: one of the same name elsewhere is not the one that is meant.
    let same = |q: &str| a.named("Compare ~/Work/w.txt with the report", q).unwrap().0;
    assert!(same("w") && same("W.txt") && !same("report") && !same("*"));
    // A plain word, a place that is allowed, one that is not there, a secret, and one outside.
    for t in ["How does this work", "I like music", "What is in Documents?", "Read ~/Work/none.txt", "Read ~/.ssh/id_rsa", "What is in my passwords folder", "Read /etc/passwd", "Go to ~", ""] {
        assert_eq!(named(t), "", "{t}");
    }
}
