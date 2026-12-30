//! One run as a whole (part 1 of docs/ui-plan.md): a request and all that went on from it, with each step,
//! who decided it, and where and why it got stuck. All of it is read from the record; nothing is kept twice.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::record::{Record, e};
use crate::sites::Site;
use crate::workflows::Workflow;

type R<T> = Result<T, String>;

/// Why a run got stuck. The words are kept in the record and shown in the window.
pub mod why {
    pub const PAGE: &str = "error on the page";
    pub const NOT_FOUND: &str = "not found";
    pub const REFUSED: &str = "refused";
    pub const QUESTION: &str = "question open";
    pub const STEPS: &str = "out of steps";
    pub const TIME: &str = "out of time";
    pub const STOPPED: &str = "stopped";
    /// The user pressed "Pause". It is over only when others took its place.
    pub const PAUSED: &str = "paused";
    pub const ENDED: &str = "service ended";
    /// The model made the same call again and again.
    pub const REPEATED: &str = "repeated step";
    /// The model gave up on a form that it had begun: the button did not lead on, or a field is empty.
    pub const STAYED: &str = "the page did not go on";
    pub const EMPTY: &str = "a required field is empty";
    /// The model or a program that it needs did not work; `error` says what.
    pub const FAILED: &str = "failed";
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    /// The first request, and all of them.
    pub id: i64,
    pub requests: Vec<i64>,
    pub text: String,
    pub workflow: String,
    /// 0 = from before versions were kept, or no workflow.
    pub version: i64,
    pub claude: bool,
    /// Seconds since 1970; an end of 0 = it is not over.
    pub start: i64,
    pub end: i64,
    /// Without the time in the queue, and how much of it was waiting for the owner.
    pub seconds: f64,
    pub waited: f64,
    pub questions: i64,
    /// What the owner said yes and no to. After "Allow all" nobody was asked.
    pub approvals: i64,
    pub refusals: i64,
    /// How the last request ended; empty = it is not over.
    pub kind: String,
    pub answer: String,
    pub rating: String,
    pub stuck: Option<Stuck>,
    pub steps: Vec<Step>,
    pub corrections: Vec<Correction>,
    /// The words for the workflow, and the how manieth run of it this is; 0 = no workflow.
    pub title: String,
    pub nth: i64,
    /// Pages that are only known from the workflow and were not reached.
    pub ahead: Vec<Ahead>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ahead {
    /// Empty = its name is not known.
    pub page: String,
    /// The button there sends the form.
    pub sends: bool,
}

impl Run {
    /// What the workflow of this run says beyond the record.
    pub fn with(mut self, w: &Workflow, site: Option<&Site>) -> Run {
        self.title = w.title.clone();
        // A run that came to its end has nothing before it.
        if let Some(f) = w.form.as_ref().filter(|_| self.end == 0 || self.stuck.is_some()) {
            let at = self.steps.iter().rev().find_map(|s| f.pages.iter().position(|p| *p == s.mark)).map_or(0, |i| i + 1);
            let name = |m: &String| site.map_or("", |s| s.heading(m)).to_string();
            self.ahead = f.pages.iter().enumerate().skip(at).filter(|(_, m)| !self.steps.iter().any(|s| s.mark == **m)).map(|(i, m)| Ahead { page: name(m), sends: f.finished && i + 1 == f.pages.len() }).collect();
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stuck {
    /// The number of the call; 0 = no call was made.
    pub call: i64,
    pub page: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// The number of the call; 0 = the model gave no readable call in this turn, or, without an error, it still thinks.
    pub call: i64,
    pub request: i64,
    /// Milliseconds since 1970.
    pub start: i64,
    /// With the thinking before it; -1 = it did not end.
    pub seconds: f64,
    /// Of these, how long it waited for the owner.
    pub waited: f64,
    /// The heading of the page and its mark, as a workflow has it. No mark = not on a page.
    pub page: String,
    pub mark: String,
    /// Which step of the workflow it is; 0 = none.
    pub step: i64,
    pub action: String,
    pub args: String,
    pub result: String,
    pub error: String,
    /// `model`, `app` or `owner`.
    pub who: String,
    pub policy: String,
    pub thinking: String,
    /// What this step asked the owner, with the answers.
    pub asked: Vec<(String, String)>,
}

/// What the owner said or changed. `kind`: `answer`, `refused`, `not sent`, `field`, and how a run went on that was
/// stuck or paused: `told` (`what` = the page, `said` = the words), `claude`, `myself`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Correction {
    pub t: i64,
    pub kind: String,
    pub what: String,
    pub said: String,
    /// Only of `told`: its number, the mark of the page, and whether the user was asked to remember it.
    pub n: i64,
    pub mark: String,
    pub kept: bool,
}

/// One line of the run history of a workflow.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Brief {
    /// The last request of the run, which shows all of it.
    pub request: i64,
    pub text: String,
    pub kind: String,
    pub version: i64,
    pub claude: bool,
    pub start: i64,
    pub end: i64,
    pub seconds: f64,
    pub waited: f64,
    pub questions: i64,
    pub stuck: Option<Stuck>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    pub n: i64,
    pub t: i64,
    pub by: String,
    pub what: String,
}

/// The runs and versions of a workflow, the newest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct History {
    pub runs: Vec<Brief>,
    pub versions: Vec<Version>,
}

/// The requests of the run that ?1 belongs to.
const RUN: &str = "with recursive up(id) as (select ?1 union select r.goes_on from requests r join up on r.id = up.id where r.goes_on is not null),
  run(id) as (select min(id) from up union select r.id from requests r join run on r.goes_on = run.id)";

/// `ask: not again` = the owner had allowed all, so this step was the model's own.
const STEPS: &str = "select ifnull(c.id, 0), t.request_id, t.started_ms,
    case when c.id is null then ifnull(t.ended_ms - t.started_ms, -1000) else ifnull(c.ended_ms - t.started_ms, -1000) end / 1000.0,
    c.page, ifnull(c.step, 0), ifnull(c.action, ''), ifnull(c.args_used, ''), case when length(ifnull(c.result_full, '')) > length(ifnull(c.result_shown, '')) then c.result_full else ifnull(c.result_shown, '') end,
    coalesce(case when c.result_shown like '<result>%' and json_valid(replace(replace(c.result_shown, '<result>', ''), '</result>', '')) then json_extract(replace(replace(c.result_shown, '<result>', ''), '</result>', ''), '$.error') end,
      t.error, case when c.id is null and (t.ended_ms is not null or r.ended_ms is not null) then 'bad_call' end, ''),
    case when c.policy in ('asked the user', 'asked by the service for the saved workflow') or c.user_answer = 'no' or c.policy like 'ask: yes%' or c.policy like 'ask: no to%' then 'owner'
      when c.policy like 'blocked%' or c.policy like 'not %' or c.policy like 'stopped%' or c.policy = 'ask: no question window' then 'app' else 'model' end,
    ifnull(c.policy, ''), ifnull(t.thinking, ''), ifnull(c.result_shown, ''),
    ifnull((select sum(answered_ms - t_ms) from (select call_id, answered_ms, t_ms from questions union all select call_id, answered_ms, t_ms from changes union all select call_id, answered_ms, t_ms from releases) where call_id = c.id and answered_ms is not null), 0) / 1000.0,
    ifnull((select json_group_array(json_array(text, ifnull(answer, ''))) from (select text, answer from questions where call_id = c.id and answered_ms is not null order by id)), '[]')
  from turns t join run on run.id = t.request_id join requests r on r.id = t.request_id left join calls c on c.turn_id = t.id
  where (c.id is not null or t.n > 0) and ifnull(t.finish, '') <> 'paused' and (r.ended_ms is null or t.started_ms < r.ended_ms) order by t.id, c.id";

/// The same without the long texts, which the list of runs does not show.
fn short_steps() -> String {
    let long = "case when length(ifnull(c.result_full, '')) > length(ifnull(c.result_shown, '')) then c.result_full else ifnull(c.result_shown, '') end";
    STEPS.replace(long, "''").replace("ifnull(c.args_used, '')", "''").replace("ifnull(t.thinking, '')", "''")
}

const CORRECTIONS: &str = "select t_ms / 1000, 'answer', text, ifnull(answer, ''), 0, 0 from questions join run on run.id = request_id where answered_ms is not null
  union all select t_ms / 1000, 'refused', target, 'no', 0, 0 from changes join run on run.id = request_id where state = 'denied'
  union all select t_ms / 1000, 'refused', detail, 'no', 0, 0 from events join run on run.id = request_id where kind like 'folder denied%'
  union all select t_ms / 1000, 'not sent', source, 'no', 0, 0 from releases join run on run.id = request_id where sent = 0
  union all select t_ms / 1000, 'field', detail, 'changed', 0, 0 from events join run on run.id = request_id where kind = 'field changed by the owner'
  union all select t_ms / 1000, json_extract(detail, '$.how'), json_extract(detail, '$.page'), json_extract(detail, '$.text'), x.id, exists (select 1 from events k where k.kind = 'remembered' and k.detail = x.id || '') from events x join run on run.id = request_id where kind = 'went on by the owner'
  order by 1";

/// In the record: a field that a model filled has another value now, and no model wrote it.
pub const FIELD: &str = "field changed by the owner";
/// In the record: a run waits, because it is stuck or paused; how it went on; and that the user was asked
/// whether to remember what was said then (the number of that event).
pub const HELD: &str = "waits for the owner";
pub const FIXED: &str = "went on by the owner";
pub const REMEMBERED: &str = "remembered";

fn page_error(shown: &str) -> bool {
    ["the page shows an error", "not taken by the page", "the page changed the text", "required and "].iter().any(|w| shown.contains(w))
}

/// Why this call did not work.
pub fn reason(error: &str, shown: &str) -> &'static str {
    match error {
        "denied" => why::REFUSED,
        "not_found" => why::NOT_FOUND,
        _ if page_error(shown) => why::PAGE,
        _ => why::FAILED,
    }
}

impl Record {
    /// The first request of its run.
    pub fn root(&self, request: i64) -> R<i64> {
        self.db().query_row(&format!("{RUN} select min(id) from run"), [request], |r| r.get(0)).map_err(e)
    }

    /// The last runs of a workflow, and its versions.
    pub fn history_of(&self, workflow: &str, limit: usize) -> R<History> {
        let list = |sql: &str| -> R<Vec<i64>> { self.db().prepare(sql).and_then(|mut q| q.query_map([workflow], |r| r.get(0))?.collect()).map_err(e) };
        let (mut runs, mut seen) = (Vec::new(), std::collections::HashSet::new());
        for id in list("select id from requests where workflow = ?1 order by id desc")? {
            if runs.len() == limit {
                break;
            }
            if seen.contains(&id) {
                continue;
            }
            let Some(r) = self.read_run(id, true)? else { continue };
            seen.extend(r.requests.iter().copied());
            runs.push(Brief { request: r.requests.last().copied().unwrap_or(id), text: r.text, kind: r.kind, version: r.version, claude: r.claude, start: r.start, end: r.end, seconds: r.seconds, waited: r.waited, questions: r.questions, stuck: r.stuck });
        }
        let versions = self.db().prepare("select n, t_ms / 1000, made_by, what from versions where name = ?1 order by n desc").and_then(|mut q| q.query_map([workflow], |r| Ok(Version { n: r.get(0)?, t: r.get(1)?, by: r.get(2)?, what: r.get(3)? }))?.collect()).map_err(e)?;
        Ok(History { runs, versions })
    }

    /// The whole run that a request belongs to. `None` = there is no such request.
    pub fn whole_run(&self, request: i64) -> R<Option<Run>> {
        self.read_run(request, false)
    }

    /// `brief`: only what one line of the run history needs.
    fn read_run(&self, request: i64, brief: bool) -> R<Option<Run>> {
        let db = self.db();
        if db.query_row("select 1 from requests where id = ?1", [request], |_| Ok(())).optional().map_err(e)?.is_none() {
            return Ok(None);
        }
        let steps = if brief { short_steps() } else { STEPS.into() };
        let mut q = db.prepare(&format!("{RUN} {steps}")).map_err(e)?;
        let rows = q.query_map([request], |r| {
            let page: Option<String> = r.get(4)?;
            let mark = page.as_deref().map_or(String::new(), crate::sites::mark);
            let s = Step { call: r.get(0)?, request: r.get(1)?, start: r.get(2)?, seconds: r.get(3)?, waited: r.get(14)?, page: page.unwrap_or_default(), mark, step: r.get(5)?, action: r.get(6)?, args: r.get(7)?, result: r.get(8)?, error: r.get(9)?, who: r.get(10)?, policy: r.get(11)?, thinking: r.get(12)?, asked: serde_json::from_str(&r.get::<_, String>(15)?).unwrap_or_default() };
            Ok((s, r.get::<_, String>(13)?))
        });
        let (steps, shown): (Vec<Step>, Vec<String>) = rows.and_then(Iterator::collect::<Result<Vec<_>, _>>).map_err(e)?.into_iter().unzip();
        let n = |sql: &str| -> R<i64> { db.query_row(&format!("{RUN} select {sql}"), [request], |r| r.get(0)).map_err(e) };
        // Everything that waited for the owner's answer; after "Allow all" that is no time at all.
        let waited = n("ifnull(sum(answered_ms - t_ms), 0) from (select answered_ms, t_ms from questions join run on run.id = request_id union all select answered_ms, t_ms from changes join run on run.id = request_id union all select answered_ms, t_ms from releases join run on run.id = request_id) where answered_ms is not null")?;
        // The same for the time that it was stuck or paused, also when it was stopped then.
        let held = n(&format!("ifnull(sum(ifnull((select min(t_ms) from events f where f.request_id = h.request_id and f.id > h.id and f.kind = '{FIXED}'), r.ended_ms) - h.t_ms), 0) from events h join run on run.id = h.request_id join requests r on r.id = h.request_id where h.kind = '{HELD}'"))?;
        let waited = waited + held;
        let open = n("(select count(*) from questions join run on run.id = request_id where answered_ms is null) + (select count(*) from changes join run on run.id = request_id where state in ('asked', 'stopped', 'not answered'))")? > 0;
        let ids = db.prepare(&format!("{RUN} select id from run order by id")).and_then(|mut q| q.query_map([request], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()).map_err(e)?;
        let (first, last) = (ids[0], ids[ids.len() - 1]);
        let head = "(select request from requests where id = ?1), (select started_ms / 1000 from requests where id = ?1),
            (select sum(max(0, ifnull(ended_ms, run_ms) - run_ms)) / 1000.0 from requests join json_each(?3) j on j.value = requests.id where run_ms is not null)";
        // The workflow of the last request that has one: a run of Claude gets it only at its end.
        let sql = format!("select {head}, ifnull(end_kind, ''), ifnull(error, ifnull(answer, '')), ifnull(rating, ''), ifnull(ended_ms / 1000, 0), teacher is not null, ifnull(why, '') from requests where id = ?2");
        let list = format!("[{}]", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
        let mut run = db
            .query_row(&sql, params![first, last, list], |r| {
                let stuck = Stuck { call: 0, page: String::new(), why: r.get(8)? };
                Ok(Run {
                    id: first, requests: vec![], text: r.get(0)?, workflow: String::new(), version: 0, claude: r.get(7)?, start: r.get(1)?, end: r.get(6)?,
                    seconds: r.get::<_, Option<f64>>(2)?.unwrap_or(0.0), waited: waited as f64 / 1000.0, questions: 0, approvals: 0, refusals: 0,
                    kind: r.get(3)?, answer: r.get(4)?, rating: r.get(5)?, stuck: Some(stuck), steps: vec![], corrections: vec![], title: String::new(), nth: 0, ahead: vec![],
                })
            })
            .map_err(e)?;
        let used = db.query_row(&format!("{RUN} select workflow, ifnull(version, 0) from requests join run using (id) where workflow is not null order by id desc limit 1"), [request], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(e)?;
        (run.workflow, run.version) = used.unwrap_or_default();
        run.questions = n("count(*) from questions join run on run.id = request_id")?;
        let kept = run.stuck.take().map(|s| s.why).unwrap_or_default();
        let holds: Option<String> = db.query_row("select case when kind = ?2 then detail end from events where request_id = ?1 and kind in (?2, ?3) order by id desc limit 1", params![last, HELD, FIXED], |r| r.get(0)).optional().map_err(e)?.flatten();
        run.stuck = match holds {
            Some(why) if run.kind.is_empty() => if why == why::PAUSED { None } else { stuck("stopped", &why, open, &steps, &shown) },
            _ => stuck(&run.kind, &kept, open, &steps, &shown),
        };
        (run.requests, run.steps) = (ids, steps);
        if brief {
            return Ok(Some(run));
        }
        if !run.workflow.is_empty() {
            // A request that went on from one with the same workflow is no run of its own.
            run.nth = db.query_row("select count(*) from requests r where workflow = ?1 and id <= ?2 and not exists (select 1 from requests o where o.id = r.goes_on and o.workflow = r.workflow)", params![run.workflow, last], |r| r.get(0)).map_err(e)?;
        }
        let events = |kind: &str| n(&format!("count(*) from events join run on run.id = request_id where kind like '{kind}'"));
        let released = |yes: u8| n(&format!("count(*) from releases join run on run.id = request_id where sent = {yes}"));
        let said = |word: &str| n(&format!("count(*) from calls c join turns t on t.id = c.turn_id join run on run.id = t.request_id where c.user_answer = '{word}'"));
        run.approvals = (said("yes")? + released(1)? + events("folder allowed%")? - events("not asked: all allowed")?).max(0);
        run.refusals = said("no")? + released(0)? + events("folder denied%")?;
        let mut q = db.prepare(&format!("{RUN} {CORRECTIONS}")).map_err(e)?;
        run.corrections = q.query_map([request], |r| {
            let (kind, what): (String, String) = (r.get(1)?, r.get(2)?);
            let mark = if kind == "told" && !what.is_empty() { crate::sites::mark(&what) } else { String::new() };
            Ok(Correction { t: r.get(0)?, kind, what, said: r.get(3)?, n: r.get(4)?, mark, kept: r.get(5)? })
        }).and_then(Iterator::collect).map_err(e)?;
        Ok(Some(run))
    }
}

/// Where a run got stuck and why. `None` = it is not over, or it came to its end.
fn stuck(kind: &str, kept: &str, open: bool, steps: &[Step], shown: &[String]) -> Option<Stuck> {
    let at = |i: Option<usize>, why: &str| {
        let s = i.map(|i| &steps[i]);
        Some(Stuck { call: s.map_or(0, |s| s.call), page: s.map(|s| s.page.clone()).unwrap_or_default(), why: why.into() })
    };
    // An earlier step that failed was got over, so only the last one counts.
    let last = steps.len().checked_sub(1);
    // The page where it gave up, and not the answer after it.
    let there = steps.iter().rposition(|s| s.action.starts_with("page.")).or(last);
    match kind {
        "" | "undo" => None,
        "cancelled" if open => at(last, why::QUESTION),
        "cancelled" => at(last, why::STOPPED),
        "interrupted" => at(last, why::ENDED),
        // The model looked again and gave up: the change before that is what did not work.
        "stopped" if [why::PAGE, why::NOT_FOUND].contains(&kept) => at(steps.iter().rposition(|s| crate::actions::is_change(&s.action) && !s.error.is_empty()).or(there), kept),
        "stopped" | "reply" if [why::STAYED, why::EMPTY].contains(&kept) => at(there, kept),
        "stopped" => at(last, if kept.is_empty() { why::FAILED } else { kept }),
        "error" => at(last, why::FAILED),
        // It ended with an answer. When its last change did not work, that is no end, also when it looked at
        // the page once more. A search that found nothing is an answer.
        _ => {
            let i = steps.iter().rposition(|s| crate::actions::is_change(&s.action))?;
            let s = &steps[i];
            (!s.error.is_empty()).then(|| at(Some(i), reason(&s.error, &shown[i]))).flatten()
        }
    }
}
