//! The requests that wait for the model (D68). One runs at a time. Programs take turns: the first
//! waiting request of each comes before the second of any, so a test run with 50 requests does not
//! hold up others. The window goes before other programs, but after three of its requests in a row
//! another program gets a turn. The answer to a question goes first, because someone is in a conversation.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many requests of one program may wait.
pub const MAX_WAITING: usize = 50;
/// How many may wait of all programs together. The window is only held to its own limit.
pub const MAX_ALL: usize = 200;
/// Requests of the window in a row while others wait.
const FRONT_ROW: u32 = 3;

#[derive(Debug, Clone)]
pub struct Job {
    pub id: i64,
    /// The D-Bus name of the program that asked.
    pub client: String,
    pub text: String,
    /// The request whose question this answers.
    pub continues: Option<i64>,
    /// Not a request to the model: undo this change of the history (D70).
    pub undo: Option<i64>,
    /// From the window: a person waits for it.
    front: bool,
    round: u64,
}

#[derive(Default)]
pub struct Queue {
    running: Option<Job>,
    waiting: Vec<Job>,
    /// The open question of each program.
    open: HashMap<String, i64>,
    /// The round now served, and the last round given to each program.
    round: u64,
    last: HashMap<String, u64>,
    /// The name of the program behind each D-Bus name.
    programs: HashMap<String, String>,
    /// Requests of the window since another program had a turn.
    row: u32,
    /// The model cannot be loaded, so nothing is started.
    paused: bool,
}

impl Queue {
    pub fn full(&self, client: &str, front: bool) -> bool {
        (!front && self.waiting.len() >= MAX_ALL) || self.waiting.iter().filter(|j| j.client == client).count() >= MAX_WAITING
    }

    pub fn question(&self, client: &str) -> Option<i64> {
        self.open.get(client).copied()
    }

    pub fn forget_question(&mut self, client: &str) {
        self.open.remove(client);
    }

    /// `continues` is the program's open question; it is open no longer.
    pub fn push(&mut self, id: i64, client: &str, text: &str, continues: Option<i64>, front: bool) {
        let round = if continues.is_some() {
            self.open.remove(client);
            self.round
        } else {
            let r = self.last.get(client).map_or(self.round, |l| (l + 1).max(self.round));
            self.last.insert(client.to_string(), r);
            r
        };
        self.waiting.push(Job { id, client: client.to_string(), text: text.to_string(), continues, undo: None, front, round });
        self.waiting.sort_by_key(|j| (j.round, j.continues.is_none(), j.id));
    }

    /// An undo waits its turn like a request.
    pub fn push_undo(&mut self, id: i64, client: &str, text: &str, change: i64, front: bool) {
        self.push(id, client, text, None, front);
        if let Some(j) = self.waiting.iter_mut().find(|j| j.id == id) {
            j.undo = Some(change);
        }
    }

    pub fn seen(&mut self, client: &str, program: &str) {
        let (waiting, running, open) = (&self.waiting, &self.running, &self.open);
        self.programs.retain(|c, _| open.contains_key(c) || waiting.iter().chain(running).any(|j| j.client == *c));
        self.programs.insert(client.to_string(), program.to_string());
    }

    pub fn program(&self, client: &str) -> &str {
        self.programs.get(client).map_or("", |p| p)
    }

    /// The window was closed and opened again: it has a new D-Bus name, and its requests and open
    /// question are its own again. Returns the unfinished ones: number, text, how many are before.
    pub fn adopt(&mut self, client: &str, program: &str) -> Vec<(i64, String, u32)> {
        self.seen(client, program);
        let old: Vec<String> = self.programs.iter().filter(|(c, p)| *p == program && *c != client).map(|(c, _)| c.clone()).collect();
        for j in self.waiting.iter_mut().chain(&mut self.running).filter(|j| old.contains(&j.client)) {
            j.client = client.to_string();
        }
        // The newest question, if there are several.
        if let Some(q) = old.iter().filter_map(|c| self.open.remove(c)).max() {
            self.open.insert(client.to_string(), q);
        }
        let mine = |id| self.running.iter().chain(&self.waiting).find(|j| j.id == id && j.client == client);
        self.order().into_iter().filter_map(|(id, before)| Some((id, mine(id)?.text.clone(), before))).collect()
    }

    /// The next request, now running. A stop meant for the one before does not reach it.
    pub fn next(&mut self, cancel: &AtomicBool) -> Option<Job> {
        if self.running.is_some() {
            return None;
        }
        // An undo needs no model.
        let first = self.turns().into_iter().find(|i| !self.paused || self.waiting[*i].undo.is_some())?;
        let job = self.waiting.remove(first);
        self.row = if job.front { self.row + 1 } else { 0 };
        self.round = self.round.max(job.round);
        let now = self.round;
        self.last.retain(|_, r| *r >= now);
        cancel.store(false, Ordering::Relaxed);
        self.running = Some(job.clone());
        Some(job)
    }

    /// The places in `waiting`, in the order in which they get their turn.
    fn turns(&self) -> Vec<usize> {
        let (mut front, mut rest): (Vec<_>, Vec<_>) = (0..self.waiting.len()).partition(|i| self.waiting[*i].front);
        front.reverse();
        rest.reverse();
        let mut row = self.row;
        std::iter::from_fn(|| {
            let from = if front.is_empty() || (row >= FRONT_ROW && !rest.is_empty()) { &mut rest } else { &mut front };
            let i = from.pop()?;
            row = if self.waiting[i].front { row + 1 } else { 0 };
            Some(i)
        })
        .collect()
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn go_on(&mut self) {
        self.paused = false;
    }

    /// The running request ended, with an open question or without.
    pub fn done(&mut self, asked: bool) {
        if let Some(j) = self.running.take().filter(|_| asked) {
            self.open.insert(j.client, j.id);
        }
    }

    pub fn running(&self) -> Option<i64> {
        self.running.as_ref().map(|j| j.id)
    }

    /// Takes a waiting request out.
    pub fn remove(&mut self, id: i64) -> bool {
        let n = self.waiting.len();
        self.waiting.retain(|j| j.id != id);
        self.waiting.len() < n
    }

    /// Every request with the number of requests before it; 0 = running, or next with nothing running.
    pub fn order(&self) -> Vec<(i64, u32)> {
        self.running.iter().chain(self.turns().into_iter().map(|i| &self.waiting[i])).enumerate().map(|(i, j)| (j.id, i as u32)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(q: &mut Queue) -> Vec<i64> {
        let c = AtomicBool::new(false);
        std::iter::from_fn(|| {
            let j = q.next(&c)?;
            q.done(false);
            Some(j.id)
        })
        .collect()
    }

    #[test]
    fn programs_take_turns() {
        let mut q = Queue::default();
        let c = AtomicBool::new(false);
        for id in 1..=4 {
            q.push(id, "tests", "x", None, false);
        }
        assert_eq!(q.next(&c).unwrap().id, 1);
        assert!(q.next(&c).is_none(), "one at a time");
        q.push(5, "window", "x", None, false);
        q.push(6, "window", "x", None, false);
        assert_eq!(q.order(), [(1, 0), (5, 1), (2, 2), (6, 3), (3, 4), (4, 5)]);
        q.done(false);
        assert_eq!(run(&mut q), [5, 2, 6, 3, 4]);
    }

    #[test]
    fn new_programs_do_not_hold_up_an_old_one() {
        let mut q = Queue::default();
        q.push(1, "window", "x", None, false);
        assert_eq!(run(&mut q), [1]);
        q.push(2, "window", "x", None, false);
        for id in 3..6 {
            q.push(id, &format!("script {id}"), "x", None, false);
        }
        // The window had its turn in this round, so these come first, but no later ones can.
        let c = AtomicBool::new(false);
        assert_eq!(q.next(&c).unwrap().id, 3);
        q.done(false);
        assert_eq!(run(&mut q), [4, 5, 2]);
    }

    #[test]
    fn a_question_belongs_to_the_program_that_was_asked() {
        let mut q = Queue::default();
        let c = AtomicBool::new(false);
        q.push(1, "window", "delete it", None, false);
        q.next(&c);
        // Typed before the question came, so it is not the answer.
        q.push(2, "window", "x", q.question("window"), false);
        q.push(3, "tests", "x", None, false);
        q.done(true);
        assert_eq!((q.question("tests"), q.question("window")), (None, Some(1)));
        q.push(4, "window", "yes", q.question("window"), false);
        assert_eq!(q.question("window"), None);
        let j = q.next(&c).unwrap();
        assert_eq!((j.id, j.continues), (4, Some(1)), "an answer goes first");
        q.done(false);
        assert_eq!(q.next(&c).unwrap().continues, None);
    }

    #[test]
    fn a_new_window_takes_over_the_requests_of_the_old_one() {
        let mut q = Queue::default();
        let c = AtomicBool::new(false);
        for (client, program) in [(":1", "agentos"), (":2", "python3")] {
            q.seen(client, program);
            q.push(client[1..].parse().unwrap(), client, "x", None, false);
        }
        q.next(&c);
        assert_eq!(q.adopt(":3", "agentos"), [(1, "x".to_string(), 0)]);
        q.done(true);
        assert_eq!((q.question(":3"), q.question(":1")), (Some(1), None));
        q.adopt(":4", "agentos");
        assert_eq!(q.question(":4"), Some(1), "the open question too");
    }

    #[test]
    fn an_undo_runs_without_the_model() {
        let mut q = Queue::default();
        q.push(1, "a", "x", None, false);
        q.push_undo(2, "a", "Undo", 7, false);
        q.pause();
        assert_eq!(run(&mut q), [2]);
        q.go_on();
        assert_eq!(run(&mut q), [1]);
    }

    #[test]
    fn a_waiting_request_can_be_taken_out() {
        let mut q = Queue::default();
        let c = AtomicBool::new(true);
        q.push(1, "a", "x", None, false);
        q.push(2, "a", "x", None, false);
        q.next(&c);
        assert!(!c.load(Ordering::Relaxed), "an old stop does not reach the next request");
        assert!(q.remove(2) && !q.remove(2) && !q.remove(1), "a running request is stopped, not taken out");
        assert_eq!(q.order(), [(1, 0)]);
        for id in 0..MAX_WAITING as i64 {
            q.push(10 + id, "a", "x", None, false);
        }
        assert!(q.full("a", false) && !q.full("b", false));
        for id in 0..(MAX_ALL - MAX_WAITING) as i64 {
            q.push(100 + id, &format!("p{}", id % 7), "x", None, false);
        }
        assert!(q.full("b", false) && !q.full("window", true), "a flood does not shut out the window");
    }

    #[test]
    fn the_window_goes_first_but_not_always() {
        let mut q = Queue::default();
        for id in 1..=3 {
            q.push(id, "tests", "x", None, false);
        }
        for id in 11..=15 {
            q.push(id, "window", "x", None, true);
        }
        let said: Vec<i64> = q.order().iter().map(|(id, _)| *id).collect();
        assert_eq!(said, [11, 12, 13, 1, 14, 15, 2, 3]);
        assert_eq!(run(&mut q), said, "what is shown is what happens");
    }

    #[test]
    fn a_paused_queue_keeps_its_requests() {
        let mut q = Queue::default();
        let c = AtomicBool::new(false);
        q.push(1, "a", "x", None, false);
        q.push(2, "a", "x", None, false);
        q.next(&c);
        q.done(false);
        q.pause();
        assert!(q.next(&c).is_none() && q.order().len() == 1);
        q.go_on();
        assert_eq!(q.next(&c).unwrap().id, 2);
    }
}
