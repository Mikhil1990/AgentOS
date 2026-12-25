//! The requests that wait for the model (D68). One runs at a time. Programs take turns: the first
//! waiting request of each comes before the second of any, so a test run with 50 requests does not
//! hold up others. The window goes before other programs, but after three of its requests in a row
//! another program gets a turn. The answer to a question goes first, because someone is in a conversation.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many requests of one program may wait.
pub const MAX_WAITING: usize = 50;
/// How many may wait of all programs together. The window is only held to its own limit.
pub const MAX_ALL: usize = 200;
/// How many of one program, and of all others than the window together, may step aside. Then new
/// ones wait until the user has answered some.
pub const MAX_ASIDE: usize = 5;
pub const ALL_ASIDE: usize = 20;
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
    /// Claude does it, not the local model (D85).
    pub claude: bool,
    /// From the window: a person waits for it.
    front: bool,
    round: u64,
    /// It stepped aside and goes on now.
    pub back: bool,
    /// Set to stop it.
    pub cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Queue {
    running: Option<Job>,
    waiting: Vec<Job>,
    /// They wait for the user or for a file, not for the model (D72).
    aside: Vec<Job>,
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
        self.waiting.push(Job { id, client: client.to_string(), text: text.to_string(), continues, undo: None, claude: false, front, round, back: false, cancel: Arc::default() });
        self.waiting.sort_by_key(|j| (j.round, j.continues.is_none(), j.id));
    }

    /// An undo waits its turn like a request.
    pub fn push_undo(&mut self, id: i64, client: &str, text: &str, change: i64, front: bool) {
        self.push(id, client, text, None, front);
        if let Some(j) = self.waiting.iter_mut().find(|j| j.id == id) {
            j.undo = Some(change);
        }
    }

    /// A request for Claude waits its turn like the others.
    pub fn push_claude(&mut self, id: i64, client: &str, text: &str, front: bool) {
        self.push(id, client, text, None, front);
        if let Some(j) = self.waiting.iter_mut().find(|j| j.id == id) {
            j.claude = true;
        }
    }

    pub fn seen(&mut self, client: &str, program: &str) {
        let (waiting, running, aside, open) = (&self.waiting, &self.running, &self.aside, &self.open);
        self.programs.retain(|c, _| open.contains_key(c) || waiting.iter().chain(running).chain(aside).any(|j| j.client == *c));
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
        for j in self.waiting.iter_mut().chain(&mut self.running).chain(&mut self.aside).filter(|j| old.contains(&j.client)) {
            j.client = client.to_string();
        }
        // The newest question, if there are several.
        if let Some(q) = old.iter().filter_map(|c| self.open.remove(c)).max() {
            self.open.insert(client.to_string(), q);
        }
        let mine = |id| self.running.iter().chain(&self.waiting).chain(&self.aside).find(|j| j.id == id && j.client == client);
        let mut all: Vec<_> = self.order().into_iter().chain(self.aside.iter().map(|j| (j.id, 0))).filter_map(|(id, before)| Some((id, mine(id)?.text.clone(), before))).collect();
        all.sort();
        all
    }

    /// The next request, now running.
    pub fn next(&mut self) -> Option<Job> {
        if self.running.is_some() {
            return None;
        }
        // An undo and Claude need no local model, and neither does the end of a stopped request.
        let first = self.turns().into_iter().find(|i| {
            let j = &self.waiting[*i];
            (!self.paused || j.undo.is_some() || j.claude || j.cancel.load(Ordering::Relaxed)) && self.room(j)
        })?;
        let job = self.waiting.remove(first);
        if !job.back {
            self.row = if job.front { self.row + 1 } else { 0 };
        }
        self.round = self.round.max(job.round);
        let now = self.round;
        self.last.retain(|_, r| *r >= now);
        self.running = Some(job.clone());
        Some(job)
    }

    /// May it start, or do too many already wait for the user?
    fn room(&self, j: &Job) -> bool {
        j.back || (self.aside.iter().filter(|a| a.client == j.client).count() < MAX_ASIDE && (j.front || self.aside.len() < ALL_ASIDE))
    }

    /// The places in `waiting`, in the order in which they get their turn.
    fn turns(&self) -> Vec<usize> {
        // Who comes back was there before all the others.
        let (back, new): (Vec<usize>, Vec<usize>) = (0..self.waiting.len()).partition(|i| self.waiting[*i].back);
        let (mut front, mut rest): (Vec<_>, Vec<_>) = new.into_iter().partition(|i| self.waiting[*i].front);
        front.reverse();
        rest.reverse();
        let mut row = self.row;
        let new = std::iter::from_fn(|| {
            let from = if front.is_empty() || (row >= FRONT_ROW && !rest.is_empty()) { &mut rest } else { &mut front };
            let i = from.pop()?;
            row = if self.waiting[i].front { row + 1 } else { 0 };
            Some(i)
        });
        back.into_iter().chain(new).collect()
    }

    /// The running request waits for the user or for a file; the model is free for another.
    pub fn step_aside(&mut self) {
        self.aside.extend(self.running.take());
    }

    pub fn is_aside(&self, id: i64) -> bool {
        self.aside.iter().any(|j| j.id == id)
    }

    /// It wants the model again. False when it had not stepped aside.
    pub fn back(&mut self, id: i64) -> bool {
        let Some(i) = self.aside.iter().position(|j| j.id == id) else { return false };
        let mut j = self.aside.remove(i);
        j.back = true;
        self.waiting.push(j);
        true
    }

    /// It is over while it was aside.
    pub fn leave(&mut self, id: i64) {
        self.aside.retain(|j| j.id != id);
    }

    /// Is it still in any part of the queue?
    pub fn knows(&self, id: i64) -> bool {
        self.running.iter().chain(&self.waiting).chain(&self.aside).any(|j| j.id == id)
    }

    /// The sign that stops a request which has started. One that comes back is over when it has its
    /// turn, so that the result of its change is written down.
    pub fn stopper(&self, id: i64) -> Option<Arc<AtomicBool>> {
        self.running.iter().chain(&self.aside).chain(self.waiting.iter().filter(|j| j.back)).find(|j| j.id == id).map(|j| j.cancel.clone())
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
        let turns = self.turns();
        // Nothing can start before the user has answered a question: that counts as one before.
        let held = self.running.is_none() && !turns.iter().any(|i| self.room(&self.waiting[*i]));
        self.running.iter().chain(turns.into_iter().map(|i| &self.waiting[i])).enumerate().map(|(i, j)| (j.id, i as u32 + held as u32)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(q: &mut Queue) -> Vec<i64> {
        std::iter::from_fn(|| {
            let j = q.next()?;
            q.done(false);
            Some(j.id)
        })
        .collect()
    }

    #[test]
    fn programs_take_turns() {
        let mut q = Queue::default();
        for id in 1..=4 {
            q.push(id, "tests", "x", None, false);
        }
        assert_eq!(q.next().unwrap().id, 1);
        assert!(q.next().is_none(), "one at a time");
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
        assert_eq!(q.next().unwrap().id, 3);
        q.done(false);
        assert_eq!(run(&mut q), [4, 5, 2]);
    }

    #[test]
    fn a_question_belongs_to_the_program_that_was_asked() {
        let mut q = Queue::default();
        q.push(1, "window", "delete it", None, false);
        q.next();
        // Typed before the question came, so it is not the answer.
        q.push(2, "window", "x", q.question("window"), false);
        q.push(3, "tests", "x", None, false);
        q.done(true);
        assert_eq!((q.question("tests"), q.question("window")), (None, Some(1)));
        q.push(4, "window", "yes", q.question("window"), false);
        assert_eq!(q.question("window"), None);
        let j = q.next().unwrap();
        assert_eq!((j.id, j.continues), (4, Some(1)), "an answer goes first");
        q.done(false);
        assert_eq!(q.next().unwrap().continues, None);
    }

    #[test]
    fn a_new_window_takes_over_the_requests_of_the_old_one() {
        let mut q = Queue::default();
        for (client, program) in [(":1", "agentos"), (":2", "python3")] {
            q.seen(client, program);
            q.push(client[1..].parse().unwrap(), client, "x", None, false);
        }
        q.next();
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
        q.push_claude(3, "a", "x", false);
        q.pause();
        assert_eq!(run(&mut q), [2, 3]);
        q.go_on();
        assert_eq!(run(&mut q), [1]);
    }

    #[test]
    fn a_waiting_request_can_be_taken_out() {
        let mut q = Queue::default();
        q.push(1, "a", "x", None, false);
        q.push(2, "a", "x", None, false);
        q.next();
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
        q.push(1, "a", "x", None, false);
        q.push(2, "a", "x", None, false);
        q.next();
        q.done(false);
        q.pause();
        assert!(q.next().is_none() && q.order().len() == 1);
        q.go_on();
        assert_eq!(q.next().unwrap().id, 2);
    }

    #[test]
    fn who_steps_aside_lets_others_go_and_comes_back_first() {
        let mut q = Queue::default();
        q.push(1, "a", "x", None, false);
        q.push(2, "b", "x", None, false);
        q.push(3, "b", "x", None, false);
        q.push(4, "window", "x", None, true);
        assert_eq!(q.next().unwrap().id, 4);
        q.step_aside();
        assert!(q.is_aside(4) && q.running().is_none() && q.stopper(4).is_some());
        assert_eq!(q.next().unwrap().id, 1);
        assert!(q.back(4) && !q.back(4) && !q.is_aside(4));
        assert_eq!(q.order(), [(1, 0), (4, 1), (2, 2), (3, 3)]);
        q.done(false);
        // Stopped now, it still gets its turn, even while the model is missing.
        q.pause();
        assert!(q.next().is_none());
        q.stopper(4).unwrap().store(true, Ordering::Relaxed);
        assert!(q.stopper(2).is_none());
        let j = q.next().unwrap();
        assert!(j.id == 4 && j.back && q.knows(4));
        q.done(true);
        assert_eq!((q.question("window"), q.knows(4)), (Some(4), false));
    }

    #[test]
    fn only_some_may_step_aside() {
        let mut q = Queue::default();
        for id in 0..8 {
            q.push(id, "a", "x", None, false);
        }
        for _ in 0..MAX_ASIDE {
            q.next().unwrap();
            q.step_aside();
        }
        assert!(q.next().is_none(), "the user has enough questions of this program");
        assert_eq!(q.order(), [(5, 1), (6, 2), (7, 3)]);
        q.push(50, "b", "x", None, false);
        assert_eq!(q.next().unwrap().id, 50, "others go on");
        q.done(false);
        // Who comes back needs no new place.
        q.back(0);
        assert_eq!(q.next().unwrap().id, 0);
        q.step_aside();
        q.leave(1);
        assert_eq!(q.next().unwrap().id, 5);
        q.step_aside();
        for id in 100..100 + (ALL_ASIDE - MAX_ASIDE) as i64 {
            q.push(id, &format!("p{}", id % 5), "x", None, false);
        }
        while q.next().is_some() {
            q.step_aside();
        }
        q.push(200, "c", "x", None, false);
        assert!(q.next().is_none());
        q.push(201, "window", "x", None, true);
        assert_eq!(q.next().unwrap().id, 201, "the window is only held to its own limit");
    }
}
