//! The full record of every request (D63): what came in, what the model got and gave, what ran,
//! and what went out. Local SQLite file, readable only by the user. Every step is written when it
//! happens, so a crash loses at most the step in progress.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use agentos_core::stream::Turn;
use rusqlite::{Connection, params};

use crate::clock::now_ms;

const SCHEMA: &str = "
create table if not exists setups (id integer primary key, first_used integer not null, text text not null unique);
create table if not exists requests (
  id integer primary key, setup_id integer not null references setups(id), started_ms integer not null, ended_ms integer,
  continues integer references requests(id), request text not null, state text, tools text,
  end_kind text, answer text, error text, rating text, rating_note text, rated_ms integer, program text, run_ms integer);
create table if not exists turns (
  id integer primary key, request_id integer not null references requests(id), n integer not null, started_ms integer not null, ended_ms integer,
  body text not null, raw_reply text, thinking text, content text, call text, finish text, error text,
  cache_n integer, prompt_n integer, prompt_ms real, predicted_n integer, predicted_ms real, unique (request_id, n));
create table if not exists calls (
  id integer primary key, turn_id integer not null references turns(id), started_ms integer not null, ended_ms integer,
  action text not null, args text not null, args_used text not null, policy text, user_answer text, result_shown text, result_full text);
create table if not exists events (id integer primary key, request_id integer references requests(id), t_ms integer not null, kind text not null, detail text not null);
create table if not exists changes (
  id integer primary key, request_id integer not null references requests(id), call_id integer references calls(id), t_ms integer not null,
  action text not null, args text not null, target text not null, question text not null,
  state text not null, answered_ms integer, ended_ms integer, result text, undo text, undone_by integer references changes(id));
create table if not exists questions (
  id integer primary key, request_id integer not null references requests(id), call_id integer not null references calls(id), t_ms integer not null,
  text text not null, options text not null, answered_ms integer, answer text);
create index if not exists turns_request on turns(request_id);
create index if not exists calls_turn on calls(turn_id);
";

/// A request of the window that a stop of the service left open: number and text.
pub type Lost = Vec<(i64, String)>;

pub struct Record(Connection, Lost);

/// One row of the history.
#[derive(Debug, Clone)]
pub struct Change {
    pub id: i64,
    /// Seconds since 1970.
    pub t: i64,
    pub action: String,
    pub target: String,
    pub state: String,
    pub result: String,
    pub can_undo: bool,
    pub undone: bool,
    pub request: String,
}

type R<T> = Result<T, String>;

fn e(x: rusqlite::Error) -> String {
    format!("record: {x}")
}

impl Record {
    pub fn open(path: &Path) -> R<Record> {
        if let Some(d) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(|x| format!("{}: {x}", d.display()))?;
        }
        // Create the file first, so it never exists with wider rights.
        std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path).map_err(|x| format!("{}: {x}", path.display()))?;
        let c = Connection::open(path).map_err(e)?;
        c.busy_timeout(std::time::Duration::from_secs(5)).map_err(e)?;
        c.query_row("pragma journal_mode=wal", [], |_| Ok(())).map_err(e)?;
        c.execute_batch("pragma synchronous=full; pragma foreign_keys=on;").map_err(e)?;
        c.execute_batch(SCHEMA).map_err(e)?;
        // Columns that an older file does not have (D68, D70, D85).
        for col in ["program text", "run_ms integer", "undo integer", "teacher text", "workflow text"] {
            let name = col.split(' ').next().unwrap_or_default();
            if c.query_row("select count(*) from pragma_table_info('requests') where name = ?1", [name], |r| r.get::<_, i64>(0)).map_err(e)? == 0 {
                c.execute(&format!("alter table requests add column {col}"), []).map_err(e)?;
            }
        }
        // Requests that a crash or a stop left open. In old files the answer to a question is a request that makes no sense alone. An undo is asked for in the history.
        let lost = c
            .prepare("select id, request from requests where end_kind is null and continues is null and undo is null and program = ?1 order by id")
            .and_then(|mut s| s.query_map([crate::WINDOW], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(e)?;
        c.execute("update requests set end_kind='interrupted' where end_kind is null", []).map_err(e)?;
        // Changes too: one that was not answered did not run; one that ran may be done or not.
        c.execute("update changes set state='not answered', result='The service stopped. Nothing was changed.', ended_ms=?1 where state='asked'", [now_ms()]).map_err(e)?;
        c.execute("update changes set state='unknown', result='The service stopped during this change. Please check the file.', ended_ms=?1 where state='running'", [now_ms()]).map_err(e)?;
        Ok(Record(c, lost))
    }

    /// Hands out the lost requests, once.
    pub fn lost(&mut self) -> Lost {
        std::mem::take(&mut self.1)
    }

    /// The model, adapter, settings and version in use; the same setup is stored once.
    pub fn setup(&self, text: &str) -> R<i64> {
        self.0.execute("insert into setups (first_used, text) values (?1, ?2) on conflict do nothing", params![now_ms(), text]).map_err(e)?;
        self.0.query_row("select id from setups where text = ?1", [text], |r| r.get(0)).map_err(e)
    }

    /// `program` is the name of the program that asked, so tests and own requests can be told apart.
    pub fn request(&self, setup: i64, text: &str, program: &str) -> R<i64> {
        self.0.execute("insert into requests (setup_id, started_ms, request, program) values (?1, ?2, ?3, ?4)", params![setup, now_ms(), text, program]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// The request is not for the model: it undoes this change.
    pub fn undo_request(&self, request: i64, change: i64) -> R<()> {
        self.0.execute("update requests set undo = ?2 where id = ?1", params![request, change]).map(|_| ()).map_err(e)
    }

    /// Claude does this request, not the local model.
    pub fn teacher(&self, request: i64) -> R<()> {
        self.0.execute("update requests set teacher = 'claude' where id = ?1", [request]).map(|_| ()).map_err(e)
    }

    /// The saved workflow that the local model got, or that Claude wrote from this request.
    pub fn workflow(&self, request: i64, name: &str) -> R<()> {
        self.0.execute("update requests set workflow = ?2 where id = ?1", params![request, name]).map(|_| ()).map_err(e)
    }

    /// How often the local model used a workflow, and how often the user marked that good and wrong.
    pub fn uses(&self, name: &str) -> R<(u32, u32, u32)> {
        self.0.query_row("select count(*), count(case when rating='good' then 1 end), count(case when rating='wrong' then 1 end) from requests where workflow = ?1 and teacher is null", [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(e)
    }

    /// The request left the queue. The time before it is waiting time.
    pub fn run(&self, request: i64) -> R<()> {
        self.0.execute("update requests set run_ms = ?2 where id = ?1", params![request, now_ms()]).map(|_| ()).map_err(e)
    }

    pub fn input(&self, request: i64, state: &str, tools: &str) -> R<()> {
        self.0.execute("update requests set state = ?2, tools = ?3 where id = ?1", params![request, state, tools]).map(|_| ()).map_err(e)
    }

    /// Before the model is asked: the exact body.
    pub fn turn(&self, request: i64, n: u32, body: &str) -> R<i64> {
        self.0.execute("insert into turns (request_id, n, started_ms, body) values (?1, ?2, ?3, ?4)", params![request, n, now_ms(), body]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// After the model answered, failed or was stopped: everything that came.
    pub fn turn_end(&self, id: i64, t: &Turn, call: &str, error: Option<&str>) -> R<()> {
        self.0
            .execute(
                "update turns set ended_ms=?2, raw_reply=?3, thinking=?4, content=?5, call=?6, finish=?7, error=?8, cache_n=?9, prompt_n=?10, prompt_ms=?11, predicted_n=?12, predicted_ms=?13 where id=?1",
                params![id, now_ms(), t.raw, t.reasoning, t.content, call, t.finish, error, t.timings.cache_n, t.timings.prompt_n, t.timings.prompt_ms, t.timings.predicted_n, t.timings.predicted_ms],
            )
            .map(|_| ())
            .map_err(e)
    }

    /// `args` as the model wrote them, `used` as they ran.
    pub fn call(&self, turn: i64, action: &str, args: &str, used: &str) -> R<i64> {
        self.0.execute("insert into calls (turn_id, started_ms, action, args, args_used) values (?1, ?2, ?3, ?4, ?5)", params![turn, now_ms(), action, args, used]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn call_end(&self, id: i64, policy: &str, shown: &str, full: &str) -> R<()> {
        self.0.execute("update calls set ended_ms=?2, policy=?3, result_shown=?4, result_full=?5 where id=?1", params![id, now_ms(), policy, shown, full]).map(|_| ()).map_err(e)
    }

    pub fn end(&self, request: i64, kind: &str, answer: &str, error: Option<&str>) -> R<()> {
        self.0.execute("update requests set ended_ms=?2, end_kind=?3, answer=?4, error=?5 where id=?1", params![request, now_ms(), kind, answer, error]).map(|_| ()).map_err(e)
    }

    /// Returns false when there is no such finished request.
    pub fn rate(&self, request: i64, rating: &str, note: &str) -> R<bool> {
        self.0.execute("update requests set rating=?2, rating_note=?3, rated_ms=?4 where id=?1 and end_kind is not null", params![request, rating, note, now_ms()]).map(|n| n == 1).map_err(e)
    }

    /// A question of the model to the user (D87), before it is shown. Without an answer it stays empty.
    pub fn question(&self, request: i64, call: i64, text: &str, options: &str) -> R<i64> {
        self.0.execute("insert into questions (request_id, call_id, t_ms, text, options) values (?1, ?2, ?3, ?4, ?5)", params![request, call, now_ms(), text, options]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// An empty answer = the user said "You decide".
    pub fn question_end(&self, id: i64, answer: &str) -> R<()> {
        self.0.execute("update questions set answered_ms=?2, answer=?3 where id=?1", params![id, now_ms(), answer]).map(|_| ()).map_err(e)
    }

    // ---------- the history of changes (D70) ----------

    /// Before the user is asked. `call` is empty for an undo from the history.
    pub fn change(&self, request: i64, call: Option<i64>, action: &str, args: &str, target: &str, question: &str) -> R<i64> {
        self.0
            .execute("insert into changes (request_id, call_id, t_ms, action, args, target, question, state) values (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'asked')", params![request, call, now_ms(), action, args, target, question])
            .map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// Yes: written before anything runs, so a crash leaves a trace.
    pub fn change_runs(&self, id: i64) -> R<()> {
        self.0.execute("update changes set state='running', answered_ms=?2 where id=?1", params![id, now_ms()]).map_err(e)?;
        self.0.execute("update calls set user_answer='yes' where id=(select call_id from changes where id=?1)", [id]).map(|_| ()).map_err(e)
    }

    /// `state`: `done`, `failed`, `denied`, `stopped`.
    pub fn change_end(&self, id: i64, state: &str, result: &str, undo: Option<&str>) -> R<()> {
        self.0.execute("update changes set state=?2, result=?3, undo=?4, ended_ms=?5, answered_ms=ifnull(answered_ms, ?5) where id=?1", params![id, state, result, undo, now_ms()]).map_err(e)?;
        if state == "denied" {
            self.0.execute("update calls set user_answer='no' where id=(select call_id from changes where id=?1)", [id]).map_err(e)?;
        }
        Ok(())
    }

    /// The undo `by` of change `id` is done: both are written together.
    pub fn undone(&mut self, id: i64, by: i64, result: &str) -> R<()> {
        let t = self.0.transaction().map_err(e)?;
        t.execute("update changes set undone_by=?2 where id=?1", params![id, by]).map_err(e)?;
        t.execute("update changes set state='done', result=?2, ended_ms=?3 where id=?1", params![by, result, now_ms()]).map_err(e)?;
        t.commit().map_err(e)
    }

    /// The thing that an earlier change made is gone for good (a draft was sent, a new event was
    /// deleted), so its undo is too. `start` is how the text of that undo begins.
    pub fn no_undo(&self, start: &str) -> R<()> {
        self.0.execute("update changes set undo=null where state='done' and undone_by is null and substr(undo, 1, length(?1)) = ?1", [start]).map(|_| ()).map_err(e)
    }

    /// The undo of a change that is done and not undone yet.
    pub fn undo_of(&self, id: i64) -> R<Option<String>> {
        use rusqlite::OptionalExtension;
        self.0.query_row("select undo from changes where id=?1 and state='done' and undone_by is null and undo is not null", [id], |r| r.get(0)).optional().map_err(e)
    }

    /// The program whose request made the change.
    pub fn program_of(&self, change: i64) -> R<String> {
        self.0.query_row("select ifnull(r.program, '') from changes c join requests r on r.id=c.request_id where c.id=?1", [change], |r| r.get(0)).map_err(e)
    }

    /// True when the request surely changed no file: no change was made, and none broke off.
    pub fn changed_nothing(&self, request: i64) -> R<bool> {
        self.0.query_row("select count(*) = 0 from changes where request_id=?1 and state in ('done', 'failed', 'running', 'unknown') and substr(action, 1, 4) not in ('web.', 'tabs', 'page', 'emai', 'cale')", [request], |r| r.get(0)).map_err(e)
    }

    /// The newest changes first, of all programs or of one.
    pub fn changes(&self, limit: u32, program: Option<&str>) -> R<Vec<Change>> {
        let mut q = self
            .0
            .prepare("select c.id, c.t_ms, c.action, c.target, c.state, ifnull(c.result, ''), c.undo is not null and c.state='done' and c.undone_by is null, c.undone_by is not null, r.request from changes c join requests r on r.id=c.request_id where ?2 is null or r.program = ?2 order by c.id desc limit ?1")
            .map_err(e)?;
        let rows = q
            .query_map(params![limit, program], |r| Ok(Change { id: r.get(0)?, t: r.get::<_, i64>(1)? / 1000, action: r.get(2)?, target: r.get(3)?, state: r.get(4)?, result: r.get(5)?, can_undo: r.get(6)?, undone: r.get(7)?, request: r.get(8)? }))
            .map_err(e)?;
        rows.collect::<Result<_, _>>().map_err(e)
    }

    /// Deletes the old versions of changes made before `before` (ms); those changes can then no
    /// longer be undone. The time comes from the history: the copies keep the date of the file.
    pub fn clean(&self, folder: &Path, before: i64) -> R<u32> {
        use rusqlite::OptionalExtension;
        let mut n = 0;
        for f in std::fs::read_dir(folder).map_err(|x| format!("{}: {x}", folder.display()))?.flatten() {
            // Our copies have the number of the change as their name. Anything else stays.
            let Some(id) = f.file_name().to_str().and_then(|s| s.parse::<i64>().ok()) else { continue };
            let row: Option<(i64, Option<String>)> = self.0.query_row("select ifnull(ended_ms, t_ms), undo from changes where id=?1 and state<>'running'", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(e)?;
            let Some((_, undo)) = row.filter(|r| r.0 < before) else { continue };
            self.event(None, "old version deleted", &format!("change {id}: {}", undo.unwrap_or_default()))?;
            self.0.execute("update changes set undo=null where id=?1", [id]).map_err(e)?;
            std::fs::remove_file(f.path()).map_err(|x| format!("{}: {x}", f.path().display()))?;
            n += 1;
        }
        Ok(n)
    }

    pub fn event(&self, request: Option<i64>, kind: &str, detail: &str) -> R<()> {
        self.0.execute("insert into events (request_id, t_ms, kind, detail) values (?1, ?2, ?3, ?4)", params![request, now_ms(), kind, detail]).map(|_| ()).map_err(e)
    }
}
