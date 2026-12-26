//! The full record of every request (D63): what came in, what the model got and gave, what ran,
//! and what went out. Local SQLite file, readable only by the user. Every step is written when it
//! happens, so a crash loses at most the step in progress.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use agentos_core::stream::Turn;
use rusqlite::{Connection, params};

use crate::clock::now_ms;
use crate::editor::Chosen;
use crate::goes_on::{self, Before, Led};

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
create table if not exists releases (
  id integer primary key, request_id integer not null references requests(id), call_id integer, t_ms integer not null,
  source text not null, text text not null, answered_ms integer, sent integer);
create table if not exists steps (id integer primary key, request_id integer not null references requests(id), n integer not null, kind text not null, text text not null);
create table if not exists versions (
  id integer primary key, name text not null, n integer not null, t_ms integer not null, made_by text not null, what text not null, run integer, text text not null, unique (name, n));
create index if not exists steps_request on steps(request_id);
create index if not exists turns_request on turns(request_id);
create index if not exists calls_turn on calls(turn_id);
";

/// A request of the window that a stop of the service left open: number and text.
pub type Lost = Vec<(i64, String)>;

/// The third takes the secret values of the vault out of all that is written (D104).
pub struct Record(Connection, Lost, Option<std::sync::Arc<crate::vault::Vault>>);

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

/// One version of a workflow with its text.
pub struct Text {
    pub n: i64,
    pub t: i64,
    pub by: String,
    pub what: String,
    pub text: String,
}

/// A finished request of the window, for its list.
pub struct Past {
    pub id: i64,
    /// Seconds since 1970.
    pub t: i64,
    pub text: String,
    pub kind: String,
    pub claude: bool,
}

/// All that the window shows of a finished request.
pub struct Whole {
    pub past: Past,
    /// The answer, or what went wrong.
    pub answer: String,
    pub seconds: f64,
    pub rating: String,
    pub note: String,
    /// Number, kind and text.
    pub steps: Vec<(u32, String, String)>,
    /// The saved workflow that was used or written; may be empty.
    pub workflow: String,
    /// Claude could do it: it needed nothing that is closed to Claude.
    pub for_claude: bool,
}

type R<T> = Result<T, String>;

const PAST: &str = "id, started_ms / 1000, request, end_kind, teacher is not null";

fn past(r: &rusqlite::Row) -> rusqlite::Result<Past> {
    Ok(Past { id: r.get(0)?, t: r.get(1)?, text: r.get(2)?, kind: r.get(3)?, claude: r.get(4)? })
}

pub(crate) fn e(x: rusqlite::Error) -> String {
    format!("record: {x}")
}

impl Record {
    pub fn guarded(mut self, v: std::sync::Arc<crate::vault::Vault>) -> Record {
        self.2 = Some(v);
        self
    }

    fn h(&self, t: &str) -> String {
        self.2.as_ref().map_or_else(|| t.to_string(), |v| v.hide(t))
    }

    pub fn open(path: &Path) -> R<Record> {
        if let Some(d) = path.parent() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d).map_err(|x| format!("{}: {x}", d.display()))?;
        }
        // Create the file first, so it never exists with wider rights.
        std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(path).map_err(|x| format!("{}: {x}", path.display()))?;
        let c = Connection::open(path).map_err(e)?;
        c.busy_timeout(std::time::Duration::from_secs(5)).map_err(e)?;
        c.query_row("pragma journal_mode=wal", [], |_| Ok(())).map_err(e)?;
        c.execute_batch("pragma synchronous=full; pragma foreign_keys=on; pragma secure_delete=on;").map_err(e)?;
        c.execute_batch(SCHEMA).map_err(e)?;
        // Columns that an older file does not have (D68, D70, D85, D89, D103, D107, D109).
        let old = ["program text", "run_ms integer", "undo integer", "teacher text", "workflow text", "goes_on integer", "version integer", "why text", "chosen text", "follow integer", "reference text"].map(|c| ("requests", c));
        for (table, col) in old.into_iter().chain([("questions", "kept integer"), ("calls", "page text"), ("calls", "step integer")]) {
            let name = col.split(' ').next().unwrap_or_default();
            if c.query_row("select count(*) from pragma_table_info(?1) where name = ?2", [table, name], |r| r.get::<_, i64>(0)).map_err(e)? == 0 {
                c.execute(&format!("alter table {table} add column {col}"), []).map_err(e)?;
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
        Ok(Record(c, lost, None))
    }

    /// For the questions about whole runs.
    pub(crate) fn db(&self) -> &Connection {
        &self.0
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
        self.0.execute("insert into requests (setup_id, started_ms, request, program) values (?1, ?2, ?3, ?4)", params![setup, now_ms(), self.h(text), program]).map_err(e)?;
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

    /// The request goes on where `old` broke off, with the same workflow when one was chosen.
    pub fn goes_on(&self, request: i64, old: i64) -> R<()> {
        self.0.execute("update requests set goes_on = ?2, chosen = (select chosen from requests where id = ?2), reference = (select reference from requests where id = ?2) where id = ?1", params![request, old]).map(|_| ()).map_err(e)
    }

    /// The one that a request goes on from.
    pub fn went_on(&self, request: i64) -> R<Option<i64>> {
        self.0.query_row("select goes_on from requests where id = ?1", [request], |r| r.get(0)).map_err(e)
    }

    /// The owner started exactly this workflow with these values (D109).
    pub fn choose(&self, request: i64, c: &Chosen) -> R<()> {
        let t = serde_json::to_string(c).map_err(|x| x.to_string())?;
        self.0.execute("update requests set chosen = ?2 where id = ?1", params![request, self.h(&t)]).map(|_| ()).map_err(e)
    }

    pub fn chosen(&self, request: i64) -> R<Option<Chosen>> {
        use rusqlite::OptionalExtension;
        let t: Option<Option<String>> = self.0.query_row("select chosen from requests where id = ?1", [request], |r| r.get(0)).optional().map_err(e)?;
        t.flatten().map(|t| serde_json::from_str(&t).map_err(|x| x.to_string())).transpose()
    }

    /// The text of a request, and whether Claude did it.
    pub fn text_of(&self, request: i64) -> R<Option<(String, bool)>> {
        use rusqlite::OptionalExtension;
        self.0.query_row("select request, teacher is not null from requests where id = ?1", [request], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(e)
    }

    /// A request of the window that worked in web pages and broke off. None = it cannot go on, or did already.
    pub fn stopped(&self, id: i64) -> R<Option<Before>> {
        use rusqlite::OptionalExtension;
        let sql = "select request, teacher is not null from requests r where id = ?1 and program = ?2 and undo is null and end_kind in ('interrupted', 'stopped', 'error', 'cancelled') and not exists (select 1 from requests n where n.goes_on = r.id)";
        if self.0.query_row(sql, params![id, crate::WINDOW], |_| Ok(())).optional().map_err(e)?.is_none() {
            return Ok(None);
        }
        self.before(id)
    }

    /// The same without the check, for a request that goes on from it already.
    pub fn before(&self, id: i64) -> R<Option<Before>> {
        // This one and all that it went on from. A number is always larger than those before it.
        const ALL: &str = "with recursive all_of(id) as (select ?1 union select r.goes_on from requests r join all_of a on r.id = a.id where r.goes_on is not null)";
        let list = |sql: &str| -> R<Vec<(String, String)>> { self.0.prepare(&format!("{ALL} {sql}")).and_then(|mut s| s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()).map_err(e) };
        let opened = list("select c.args_used, '' from calls c join turns t on t.id = c.turn_id where t.request_id in all_of and c.action = 'web.open' and c.result_shown like '%\"ok\":true%' order by c.id desc limit 1")?;
        let url = opened.first().and_then(|(a, _)| serde_json::from_str::<serde_json::Value>(a).ok()).and_then(|v| v["url"].as_str().map(str::to_string));
        let Some(url) = url else { return Ok(None) };
        let (text, claude) = self.0.query_row("select request, teacher is not null from requests where id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
        let led: Vec<(i64, Led)> = list(&format!("select detail, '' from events where request_id in all_of and kind = '{}' order by id", goes_on::PAGE))?.iter().filter_map(|(d, _)| Led::from_text(d)).collect();
        let tab = list(&format!("select detail, '' from events where request_id in all_of and kind = '{}' order by id desc limit 1", goes_on::TAB))?.pop().map(|x| x.0);
        let answers = list("select text, answer from questions where request_id in all_of and answered_ms is not null order by id")?;
        // Of those that failed or broke off nobody knows whether the site got them.
        let all = list("select target, ifnull(call_id, 0) || '' from changes where request_id in all_of and state in ('done', 'failed', 'running', 'unknown') and (action = 'page.click' and (target like 'button %' or target like 'submit %') or action = 'page.type' and json_extract(args, '$.submit') = 'yes') order by id")?;
        let led_on = |call: &str| led.iter().any(|(c, l)| c.to_string() == call && l.fields);
        let mut pressed: Vec<String> = Vec::new();
        let mut ended = true;
        for (i, (target, call)) in all.iter().enumerate() {
            // "Next" also leads to the last page, that only shows all values: it is no sending button when it
            // led on elsewhere, and something was pressed after it.
            let leads = i + 1 < all.len() && led.iter().any(|(c, _)| c.to_string() == *call) && all.iter().any(|(t, c)| t == target && led_on(c));
            if !led_on(call) && !leads {
                ended &= led.iter().any(|(c, _)| c.to_string() == *call);
                if !pressed.contains(target) {
                    pressed.push(target.clone());
                }
            }
        }
        Ok(Some(Before { told: vec![], text, claude, led: led.into_iter().map(|x| x.1).collect(), pressed, ended, url, tab, answers }))
    }

    /// The saved workflow that the local model got, or that Claude wrote from this request, as it is now.
    pub fn workflow(&self, request: i64, name: &str) -> R<()> {
        self.0.execute("update requests set workflow = ?2, version = (select max(n) from versions where name = ?2) where id = ?1", params![request, name]).map(|_| ()).map_err(e)
    }

    /// The request left the queue. The time before it is waiting time.
    pub fn run(&self, request: i64) -> R<()> {
        self.0.execute("update requests set run_ms = ?2 where id = ?1", params![request, now_ms()]).map(|_| ()).map_err(e)
    }

    pub fn input(&self, request: i64, state: &str, tools: &str) -> R<()> {
        self.0.execute("update requests set state = ?2, tools = ?3 where id = ?1", params![request, self.h(state), tools]).map(|_| ()).map_err(e)
    }

    /// Before the model is asked: the exact body.
    pub fn turn(&self, request: i64, n: u32, body: &str) -> R<i64> {
        self.0.execute("insert into turns (request_id, n, started_ms, body) values (?1, ?2, ?3, ?4)", params![request, n, now_ms(), self.h(body)]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// After the model answered, failed or was stopped: everything that came.
    pub fn turn_end(&self, id: i64, t: &Turn, call: &str, error: Option<&str>) -> R<()> {
        self.0
            .execute(
                "update turns set ended_ms=?2, raw_reply=?3, thinking=?4, content=?5, call=?6, finish=?7, error=?8, cache_n=?9, prompt_n=?10, prompt_ms=?11, predicted_n=?12, predicted_ms=?13 where id=?1",
                params![id, now_ms(), self.h(&t.raw), self.h(&t.reasoning), self.h(&t.content), self.h(call), t.finish, error.map(|e| self.h(e)), t.timings.cache_n, t.timings.prompt_n, t.timings.prompt_ms, t.timings.predicted_n, t.timings.predicted_ms],
            )
            .map(|_| ())
            .map_err(e)
    }

    /// `args` as the model wrote them, `used` as they ran.
    pub fn call(&self, turn: i64, action: &str, args: &str, used: &str) -> R<i64> {
        self.0.execute("insert into calls (turn_id, started_ms, action, args, args_used) values (?1, ?2, ?3, ?4, ?5)", params![turn, now_ms(), action, self.h(args), self.h(used)]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// Which step of the workflow a call is, and on which page it was made.
    pub fn place(&self, call: i64, step: Option<usize>, page: Option<&str>) -> R<()> {
        self.0.execute("update calls set step = ifnull(?2, step), page = ifnull(?3, page) where id = ?1", params![call, step.map(|s| s as i64), page.map(|p| self.h(p))]).map(|_| ()).map_err(e)
    }

    /// The newest text of a workflow: its number, who made it, in which run, and the text.
    pub fn last_version(&self, name: &str) -> R<Option<(i64, String, Option<i64>, String)>> {
        use rusqlite::OptionalExtension;
        self.0.query_row("select n, made_by, run, text from versions where name = ?1 order by n desc limit 1", [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional().map_err(e)
    }

    /// The newest texts of a workflow, the newest first.
    pub fn versions_of(&self, name: &str, limit: usize) -> R<Vec<Text>> {
        let mut q = self.0.prepare("select n, t_ms / 1000, made_by, what, text from versions where name = ?1 order by n desc limit ?2").map_err(e)?;
        q.query_map(params![name, limit as i64], |r| Ok(Text { n: r.get(0)?, t: r.get(1)?, by: r.get(2)?, what: r.get(3)?, text: r.get(4)? })).and_then(Iterator::collect).map_err(e)
    }

    pub fn version_text(&self, name: &str, n: i64) -> R<Option<String>> {
        use rusqlite::OptionalExtension;
        self.0.query_row("select text from versions where name = ?1 and n = ?2", params![name, n], |r| r.get(0)).optional().map_err(e)
    }

    /// Writes a new version down; in place of the newest one when `again`. Returns its number.
    pub fn version(&self, name: &str, text: &str, by: &str, what: &str, run: Option<i64>, again: bool) -> R<i64> {
        let last = self.last_version(name)?.map_or(0, |v| v.0);
        let n = if again { last } else { last + 1 };
        let sql = "insert into versions (name, n, t_ms, made_by, what, run, text) values (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            on conflict (name, n) do update set t_ms = excluded.t_ms, made_by = excluded.made_by, what = excluded.what, text = excluded.text";
        self.0.execute(sql, params![name, n, now_ms(), by, self.h(what), run, self.h(text)]).map(|_| n).map_err(e)
    }

    /// A thought that was thrown away, because the user paused the request meanwhile.
    pub fn dropped(&self, turn: i64) -> R<()> {
        self.0.execute("update turns set finish = 'paused', error = null where id = ?1", [turn]).map(|_| ()).map_err(e)
    }

    /// The user said how a request goes on that was stuck, paused or over: `told`, `claude` or `myself`, the
    /// words, and the page where it was.
    pub fn fixed(&self, request: i64, how: &str, text: &str, page: &str) -> R<()> {
        self.event(Some(request), crate::runs::FIXED, &serde_json::json!({"how": how, "text": text, "page": page}).to_string())
    }

    /// The user was asked whether to remember what they said then (the number of that event).
    pub fn remembered(&self, request: i64, n: i64) -> R<()> {
        self.event(Some(request), crate::runs::REMEMBERED, &n.to_string())
    }

    /// What the user said that this request and those before it should do.
    pub fn told(&self, request: i64) -> R<Vec<String>> {
        let sql = "with recursive all_of(id) as (select ?1 union select r.goes_on from requests r join all_of a on r.id = a.id where r.goes_on is not null)
            select json_extract(detail, '$.text') from events where request_id in all_of and kind = ?2 and json_extract(detail, '$.how') = 'told' order by id";
        self.0.prepare(sql).and_then(|mut q| q.query_map(params![request, crate::runs::FIXED], |r| r.get(0))?.collect()).map_err(e)
    }

    /// The heading of the page where a request was last.
    pub fn last_page(&self, request: i64) -> R<String> {
        use rusqlite::OptionalExtension;
        let sql = "select c.page from calls c join turns t on t.id = c.turn_id where t.request_id = ?1 and c.page is not null order by c.id desc limit 1";
        self.0.query_row(sql, [request], |r| r.get(0)).optional().map(Option::unwrap_or_default).map_err(e)
    }

    /// The text as the record keeps it.
    pub fn hidden(&self, t: &str) -> String {
        self.h(t)
    }

    /// Why the service ended a request that has no answer, in a word of `runs::why`.
    pub fn why(&self, request: i64, why: &str) -> R<()> {
        self.0.execute("update requests set why = ?2 where id = ?1", params![request, why]).map(|_| ()).map_err(e)
    }

    pub fn call_end(&self, id: i64, policy: &str, shown: &str, full: &str) -> R<()> {
        self.0.execute("update calls set ended_ms=?2, policy=?3, result_shown=?4, result_full=?5 where id=?1", params![id, now_ms(), policy, self.h(shown), self.h(full)]).map(|_| ()).map_err(e)
    }

    pub fn end(&self, request: i64, kind: &str, answer: &str, error: Option<&str>) -> R<()> {
        self.0.execute("update requests set ended_ms=?2, end_kind=?3, answer=?4, error=?5 where id=?1", params![request, now_ms(), kind, self.h(answer), error.map(|e| self.h(e))]).map(|_| ()).map_err(e)
    }

    /// Returns false when there is no such finished request.
    pub fn rate(&self, request: i64, rating: &str, note: &str) -> R<bool> {
        self.0.execute("update requests set rating=?2, rating_note=?3, rated_ms=?4 where id=?1 and end_kind is not null", params![request, rating, self.h(note), now_ms()]).map(|n| n == 1).map_err(e)
    }

    /// A question of the model to the user (D87), before it is shown. Without an answer it stays empty.
    pub fn question(&self, request: i64, call: i64, text: &str, options: &str) -> R<i64> {
        self.0.execute("insert into questions (request_id, call_id, t_ms, text, options) values (?1, ?2, ?3, ?4, ?5)", params![request, call, now_ms(), self.h(text), self.h(options)]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    /// An empty answer = the user said "You decide", or "It is in my request". `kept` = always use it.
    pub fn question_end(&self, id: i64, answer: &str, kept: bool) -> R<()> {
        self.0.execute("update questions set answered_ms=?2, answer=?3, kept=?4 where id=?1", params![id, now_ms(), self.h(answer), kept]).map(|_| ()).map_err(e)
    }

    /// The user is asked whether exactly this text may go to Anthropic (D91).
    pub fn release(&self, request: i64, call: Option<i64>, source: &str, text: &str) -> R<i64> {
        self.0.execute("insert into releases (request_id, call_id, t_ms, source, text) values (?1, ?2, ?3, ?4, ?5)", params![request, call, now_ms(), self.h(source), self.h(text)]).map_err(e)?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn release_end(&self, id: i64, sent: bool) -> R<()> {
        self.0.execute("update releases set answered_ms=?2, sent=?3 where id=?1", params![id, now_ms(), sent]).map(|_| ()).map_err(e)
    }

    /// The workflow of a request, and whether Claude did it.
    pub fn workflow_of(&self, request: i64) -> R<Option<(String, bool)>> {
        use rusqlite::OptionalExtension;
        self.0.query_row("select workflow, teacher is not null from requests where id = ?1 and workflow is not null", [request], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(e)
    }

    /// The last request of the window that a workflow got wrong. Claude can do it again.
    pub fn last_wrong(&self, workflow: &str) -> R<String> {
        use rusqlite::OptionalExtension;
        let r = self.0.query_row("select request from requests where workflow = ?1 and rating = 'wrong' and program = ?2 order by id desc limit 1", params![workflow, crate::WINDOW], |r| r.get(0)).optional().map_err(e)?;
        Ok(r.unwrap_or_default())
    }

    /// A step as the window showed it.
    pub fn step(&self, request: i64, n: u32, kind: &str, text: &str) -> R<()> {
        self.0.execute("insert into steps (request_id, n, kind, text) values (?1, ?2, ?3, ?4)", params![request, n, kind, self.h(text)]).map(|_| ()).map_err(e)
    }

    /// Finished requests of the window, the newest first; only those before `before`, if it is not 0.
    /// Undos are left out: they stand in the history of changes.
    pub fn past(&self, limit: u32, before: i64) -> R<Vec<Past>> {
        let sql = format!("select {PAST} from requests r where program = ?1 and end_kind is not null and undo is null and (?2 = 0 or id < ?2) and not exists (select 1 from requests n where n.goes_on = r.id and n.end_kind is not null) order by id desc limit ?3");
        let mut q = self.0.prepare(&sql).map_err(e)?;
        let rows = q.query_map(params![crate::WINDOW, before, limit], past).map_err(e)?;
        let mut l = rows.collect::<Result<Vec<Past>, _>>().map_err(e)?;
        for p in &mut l {
            if let Some((t, _)) = self.text_of(self.root(p.id)?)? {
                p.text = t;
            }
        }
        Ok(l)
    }

    /// One finished request of the window.
    pub fn whole(&self, id: i64) -> R<Option<Whole>> {
        use rusqlite::OptionalExtension;
        let may = crate::claude::MAY.map(|a| format!("'{a}'")).join(", ");
        let sql = format!("select {PAST}, ifnull(error, ifnull(answer, '')), max(0, ifnull(ended_ms, started_ms) - ifnull(run_ms, started_ms)) / 1000.0, ifnull(rating, ''), ifnull(rating_note, ''), ifnull(workflow, ''), not exists (select 1 from calls c join turns t on t.id = c.turn_id where t.request_id = requests.id and c.action not in ('suggest', 'tools.find', {may}) and c.action not like 'web.%' and c.action not like 'tabs.%') from requests where id = ?1 and program = ?2 and end_kind is not null");
        let w = self.0.query_row(&sql, params![id, crate::WINDOW], |r| Ok(Whole { past: past(r)?, answer: r.get(5)?, seconds: r.get(6)?, rating: r.get(7)?, note: r.get(8)?, steps: vec![], workflow: r.get(9)?, for_claude: r.get(10)? })).optional().map_err(e)?;
        let Some(mut w) = w else { return Ok(None) };
        let read = |sql: &str| -> R<Vec<(u32, String, String)>> { self.0.prepare(sql).and_then(|mut s| s.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect()).map_err(e) };
        w.steps = read("select n, kind, text from steps where request_id = ?1 order by id")?;
        if w.steps.is_empty() {
            // From before the steps were kept: the bare calls.
            w.steps = read("select t.n, c.action, c.args_used from calls c join turns t on t.id = c.turn_id where t.request_id = ?1 and c.action not in ('reply', 'ask', 'suggest') order by c.id")?;
            for s in &mut w.steps {
                s.2 = crate::agent::old_step(&s.1, &s.2);
                s.1 = "call".into();
            }
        }
        Ok(Some(w))
    }

    // ---------- the history of changes (D70) ----------

    /// Before the user is asked. `call` is empty for an undo from the history.
    pub fn change(&self, request: i64, call: Option<i64>, action: &str, args: &str, target: &str, question: &str) -> R<i64> {
        self.0
            .execute("insert into changes (request_id, call_id, t_ms, action, args, target, question, state) values (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'asked')", params![request, call, now_ms(), action, self.h(args), self.h(target), self.h(question)])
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
        self.0.execute("update changes set state=?2, result=?3, undo=?4, ended_ms=?5, answered_ms=ifnull(answered_ms, ?5) where id=?1", params![id, state, self.h(result), undo, now_ms()]).map_err(e)?;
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
        self.changes_of(limit, program, None)
    }

    /// The same, of one request only.
    pub fn changes_of(&self, limit: u32, program: Option<&str>, request: Option<i64>) -> R<Vec<Change>> {
        let mut q = self
            .0
            .prepare("select c.id, c.t_ms, c.action, c.target, c.state, ifnull(c.result, ''), c.undo is not null and c.state='done' and c.undone_by is null, c.undone_by is not null, r.request from changes c join requests r on r.id=c.request_id where (?2 is null or r.program = ?2) and (?3 is null or r.id = ?3) order by c.id desc limit ?1")
            .map_err(e)?;
        let rows = q
            .query_map(params![limit, program, request], |r| Ok(Change { id: r.get(0)?, t: r.get::<_, i64>(1)? / 1000, action: r.get(2)?, target: r.get(3)?, state: r.get(4)?, result: r.get(5)?, can_undo: r.get(6)?, undone: r.get(7)?, request: r.get(8)? }))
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
        self.0.execute("insert into events (request_id, t_ms, kind, detail) values (?1, ?2, ?3, ?4)", params![request, now_ms(), kind, self.h(detail)]).map(|_| ()).map_err(e)
    }
}
