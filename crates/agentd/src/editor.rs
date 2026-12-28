//! The editor of the window (part 3 of docs/ui-plan.md): a workflow with all that the owner can change.

use agentos_core::types::{Ordered, Scalar};
use agentos_core::vocab::Vocab;
use serde::{Deserialize, Serialize};

use crate::record::Record;
use crate::sites::Site;
use crate::vault::{self, Vault};
use crate::workflows::{self, Fault, PageText, State, Workflow, one_line};

/// Goes to the window as JSON.
#[derive(Debug, Serialize)]
pub struct Shown {
    name: String,
    title: String,
    when: String,
    examples: Vec<String>,
    inputs: Vec<(String, String)>,
    asks: Vec<Ask>,
    steps: Vec<Step>,
    own: Vec<String>,
    /// Not changed in the window, but Claude gets them when it edits the workflow.
    check: String,
    problems: Vec<String>,
    state: &'static str,
    area: String,
    /// Only of a web form: its site, whether it was done to its end, its pages.
    site: String,
    finished: bool,
    pages: Vec<Page>,
    /// The number of the newest text.
    version: i64,
    /// What a step can do, with the names of its arguments. Empty for a form, whose steps are ours.
    actions: Vec<(String, Vec<String>)>,
    /// What is wrong with the file, each with its place. Then it is not used.
    faults: Vec<Fault>,
    /// The parts that the owner wrote.
    yours: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Ask {
    name: String,
    question: String,
    options: Vec<String>,
    answer: String,
    /// The key of My data that has the answer already.
    key: String,
    /// It confirms something, so no answer is kept for it.
    each: bool,
    /// An ID number or the like: it is only typed when its field is there.
    secret: bool,
}

#[derive(Debug, Serialize)]
struct Step {
    action: String,
    args: Vec<(String, String)>,
    note: String,
}

#[derive(Debug, Serialize)]
struct Page {
    mark: String,
    /// Empty = the page has none that may be shown.
    heading: String,
    text: String,
    sends: bool,
}

pub fn show(w: &Workflow, version: i64, site: Option<&Site>, v: &Vault, vocab: &Vocab, may: &[&str]) -> Shown {
    let form = w.form.as_ref();
    let web = w.steps.iter().any(|s| ["page.fill", "page.type"].contains(&s.action.as_str()));
    let ask = |a: &crate::workflows::Ask| {
        let secret = vault::wants_secret(&a.question, &a.name, !a.options.is_empty());
        let known = v.get(secret.as_deref().unwrap_or(&a.name)).filter(|e| web && (e.secret || vault::may_save(&a.question, &a.name)));
        Ask { name: a.name.clone(), question: a.question.clone(), options: a.options.clone(), answer: a.kept().unwrap_or_default().into(), key: known.map(|e| e.key).unwrap_or_default(), each: vault::declares(&a.question), secret: secret.is_some() }
    };
    let pages = form.map_or(vec![], |f| {
        let text = |m: &String| f.notes.iter().find(|n| n.page == *m).map_or(String::new(), |n| n.text.clone());
        f.pages.iter().enumerate().map(|(i, m)| Page { mark: m.clone(), heading: site.map_or("", |s| s.heading(m)).into(), text: text(m), sends: f.finished && i + 1 == f.pages.len() }).collect()
    });
    let args = |a: &str| vocab.actions.get(a).map(|x| x.args.iter().map(|a| a.name.clone()).collect::<Vec<_>>());
    Shown {
        name: w.name.clone(),
        title: w.title.clone(),
        when: w.when.clone(),
        examples: w.examples.clone(),
        inputs: w.inputs.iter().map(|i| (i.name.clone(), i.about.clone())).collect(),
        asks: w.asks.iter().map(ask).collect(),
        steps: w.steps.iter().map(|s| Step { action: s.action.clone(), args: s.args.0.iter().map(|(k, v)| (k.clone(), v.to_string())).collect(), note: s.note.clone() }).collect(),
        own: w.own.clone(),
        check: w.check.clone(),
        problems: w.problems.clone(),
        state: w.state.word(),
        area: w.area().into(),
        site: form.map(|f| f.site.clone()).unwrap_or_default(),
        finished: form.is_none_or(|f| f.finished),
        pages,
        version,
        faults: w.faults(vocab, may),
        yours: w.yours.clone(),
        actions: if form.is_some() { vec![] } else { may.iter().filter_map(|a| Some((a.to_string(), args(a)?))).collect() },
    }
}

/// What comes back from the window: all that the owner can change.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Edited {
    title: String,
    when: String,
    examples: Vec<String>,
    asks: Vec<NewAsk>,
    /// Not of a form.
    #[serde(default)]
    steps: Vec<NewStep>,
    own: Vec<String>,
    /// The mark of a page and its instruction.
    #[serde(default)]
    pages: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct NewAsk {
    /// Empty = a new question.
    name: String,
    question: String,
    options: Vec<String>,
    answer: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct NewStep {
    action: String,
    args: Vec<(String, String)>,
    note: String,
}

/// Writes the owner's fields into the workflow as it is now. Returns what is wrong; then it is not saved.
pub fn apply(w: &mut Workflow, e: Edited, v: &Vault, vocab: &Vocab, may: &[&str]) -> Vec<Fault> {
    let old = w.clone();
    let t = |t: &str| one_line(&v.hide(t));
    let list = |l: &[String]| l.iter().map(|x| t(x)).collect::<Vec<_>>();
    let mut wrong: Vec<Fault> = Vec::new();
    (w.title, w.when, w.examples, w.own) = (t(&e.title), t(&e.when), list(&e.examples), list(&e.own));
    for (at, x) in [("title", &w.title), ("when", &w.when)] {
        if x.is_empty() {
            wrong.push((at.into(), "Write a few words here.".into()));
        }
    }
    w.asks.clear();
    for (i, a) in e.asks.iter().enumerate() {
        let (question, answer) = (t(&a.question), t(&a.answer));
        let mut name = a.name.clone();
        if name.is_empty() {
            let base = Some(vault::slug(&question)).filter(|s| !s.is_empty()).unwrap_or_else(|| "question".into());
            let taken = |n: &str| w.asks.iter().any(|b| b.name == n) || e.asks.iter().any(|b| b.name == n) || w.inputs.iter().any(|b| b.name == n);
            name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}_{n}"))).find(|n| !taken(n)).unwrap_or(base);
        }
        if !answer.is_empty() && vault::declares(&question) {
            wrong.push((format!("asks.{i}.answer"), "This confirms something, so you are asked each time. Leave the answer empty.".into()));
        }
        if !answer.is_empty() && !answer.starts_with(vault::WORD) && vault::wants_secret(&question, &name, !a.options.is_empty()).is_some() {
            wrong.push((format!("asks.{i}.answer"), "This is a secret value. Save it under My data, and leave the answer empty.".into()));
        }
        let mut n = workflows::Ask { name, question, options: list(&a.options), keep: Default::default(), answer: String::new(), asked: 0 };
        n.set(&answer);
        w.asks.push(n);
    }
    if let Some(f) = &mut w.form {
        f.notes = e.pages.iter().filter(|(_, x)| !x.trim().is_empty()).map(|(page, x)| PageText { page: page.clone(), text: t(x) }).collect();
    } else {
        w.steps = e.steps.iter().map(|s| workflows::Step { action: s.action.clone(), args: Ordered(s.args.iter().filter(|(_, x)| !x.trim().is_empty()).map(|(k, x)| (k.clone(), Scalar::Text(t(x)))).collect()), note: t(&s.note) }).collect();
    }
    mark_yours(w, &old);
    wrong.extend(w.faults(vocab, may));
    wrong
}

/// What the owner said to a run that was stuck, as an instruction for later runs (D112): of the page with this mark,
/// or of the whole workflow when it is empty. `instead` = the number of the instruction that it replaces; 0 = none.
pub fn remember(w: &mut Workflow, page: &str, instead: usize, text: &str, v: &Vault, vocab: &Vocab, may: &[&str]) -> Vec<Fault> {
    let old = w.clone();
    let text = one_line(&v.hide(text));
    if text.is_empty() {
        return vec![("text".into(), "Write a few words here.".into())];
    }
    match (&mut w.form, page) {
        (_, "") if instead > 0 => match w.own.get_mut(instead - 1) {
            Some(t) => *t = text,
            None => return vec![("own".into(), "This instruction is not there any more.".into())],
        },
        (_, "") => w.own.push(text),
        (Some(f), m) if f.pages.iter().any(|p| p == m) => {
            f.notes.retain(|n| n.page != m);
            f.notes.push(PageText { page: m.into(), text });
        }
        _ => return vec![("page".into(), "The workflow does not know this page.".into())],
    }
    mark_yours(w, &old);
    w.faults(vocab, may)
}

/// The owner wrote what is new; a mark of "good" was for the old text.
fn mark_yours(w: &mut Workflow, old: &Workflow) {
    let asks = |w: &Workflow| w.asks.iter().map(|a| (a.name.clone(), a.question.clone(), a.options.clone())).collect::<Vec<_>>();
    w.yours.clone_from(&old.yours);
    for (k, new) in [("title", w.title != old.title), ("when", w.when != old.when), ("examples", w.examples != old.examples), ("asks", asks(w) != asks(old))] {
        if new && !w.is_yours(k) {
            w.yours.push(k.into());
        }
    }
    if w.state == State::Checked && !changes(old, w, None).is_empty() {
        w.state = State::New;
    }
}

/// The texts of an old version again. What is known of a form today stays known. The rules of today hold for them
/// too: a value that became secret since then is not written back, and no answer that may not be kept.
pub fn back(w: &mut Workflow, then: Workflow, v: &Vault, vocab: &Vocab, may: &[&str]) -> Vec<Fault> {
    let old = w.clone();
    let form = match (&old.form, then.form.as_ref()) {
        (Some(now), t) => Some(workflows::Form { notes: t.map_or(vec![], |t| t.notes.iter().filter(|n| now.pages.contains(&n.page)).cloned().collect()), ..now.clone() }),
        (None, _) => None,
    };
    let then = without_secrets(then, v);
    *w = Workflow { name: old.name.clone(), learned: old.learned.clone(), state: old.state, form, ..then };
    if old.form.is_some() {
        (w.steps, w.inputs) = (old.steps.clone(), old.inputs.clone());
    }
    mark_yours(w, &old);
    w.faults(vocab, may)
}

/// The proposal of Claude that the owner accepted. It was made from the text that is there now. A mark of "good" was
/// for the old text; what the owner wrote stays marked as theirs.
pub fn accept(w: &mut Workflow, new: Workflow, v: &Vault, vocab: &Vocab, may: &[&str]) -> Vec<Fault> {
    let state = if w.state == State::Checked { State::New } else { w.state };
    *w = Workflow { name: w.name.clone(), learned: w.learned.clone(), state, ..without_secrets(new, v) };
    w.faults(vocab, may)
}

fn without_secrets(mut w: Workflow, v: &Vault) -> Workflow {
    let hide = |t: &mut String| *t = v.hide(t);
    [&mut w.title, &mut w.when, &mut w.check].into_iter().chain(&mut w.examples).chain(&mut w.own).chain(&mut w.problems).for_each(hide);
    w.inputs.iter_mut().for_each(|i| hide(&mut i.about));
    w.form.iter_mut().flat_map(|f| &mut f.notes).for_each(|n| hide(&mut n.text));
    for a in &mut w.asks {
        [&mut a.question, &mut a.answer].into_iter().chain(&mut a.options).for_each(hide);
        let secret = !a.answer.starts_with(vault::WORD) && vault::wants_secret(&a.question, &a.name, !a.options.is_empty()).is_some();
        if !a.answer.is_empty() && (secret || vault::declares(&a.question)) {
            a.set("");
        }
    }
    for s in &mut w.steps {
        hide(&mut s.note);
        for (_, x) in &mut s.args.0 {
            if let Scalar::Text(t) = x {
                hide(t);
            }
        }
    }
    w
}

/// One line of the difference: what it is, how it was, how it is now. An empty text = it was not there.
pub type Changed = (String, String, String);

pub fn changes(old: &Workflow, new: &Workflow, site: Option<&Site>) -> Vec<Changed> {
    let mut l: Vec<Changed> = Vec::new();
    let mut add = |what: String, a: String, b: String| {
        if a != b {
            l.push((what, a, b));
        }
    };
    add("Title".into(), old.title.clone(), new.title.clone());
    add("When to use it".into(), old.when.clone(), new.when.clone());
    let list = |add: &mut dyn FnMut(String, String, String), what: &str, a: &[String], b: &[String]| {
        // What stands in both is no change, also when it moved.
        let (gone, more): (Vec<_>, Vec<_>) = (a.iter().filter(|x| !b.contains(x)).collect(), b.iter().filter(|x| !a.contains(x)).collect());
        for i in 0..gone.len().max(more.len()) {
            add(what.into(), gone.get(i).map(|s| s.to_string()).unwrap_or_default(), more.get(i).map(|s| s.to_string()).unwrap_or_default());
        }
    };
    list(&mut add, "Example", &old.examples, &new.examples);
    list(&mut add, "Your instruction", &old.own, &new.own);
    let inputs = |w: &Workflow| w.inputs.iter().map(|i| format!("{}: {}", i.name.replace('_', " "), i.about)).collect::<Vec<_>>();
    list(&mut add, "What a request must say", &inputs(old), &inputs(new));
    let notes = |w: &Workflow| w.form.as_ref().map_or(vec![], |f| f.notes.clone());
    let (a, b) = (notes(old), notes(new));
    let text = |l: &[PageText], m: &str| l.iter().find(|n| n.page == m).map(|n| n.text.clone()).unwrap_or_default();
    let mut marks: Vec<&String> = a.iter().chain(&b).map(|n| &n.page).collect();
    marks.dedup();
    let mut seen = Vec::new();
    for m in marks {
        if seen.contains(&m) {
            continue;
        }
        seen.push(m);
        let n = new.form.as_ref().and_then(|f| f.pages.iter().position(|p| p == m)).map_or(0, |i| i + 1);
        let name = Some(site.map_or("", |s| s.heading(m))).filter(|h| !h.is_empty()).map_or(format!("page {n}"), |h| format!("page {n}, {h}"));
        add(format!("Your instruction for {name}"), text(&a, m), text(&b, m));
    }
    let ask = |a: &workflows::Ask| format!("{}{}{}", a.question, if a.options.is_empty() { String::new() } else { format!(" ({})", a.options.join(" | ")) }, a.kept().map_or(String::new(), |t| format!(" Always: {t}")));
    for a in &old.asks {
        add("Question".into(), ask(a), new.asks.iter().find(|b| b.name == a.name).map(ask).unwrap_or_default());
    }
    for b in new.asks.iter().filter(|b| !old.asks.iter().any(|a| a.name == b.name)) {
        add("Question".into(), String::new(), ask(b));
    }
    if new.form.is_none() {
        let steps = |w: &Workflow| w.steps_text().lines().map(|t| t.split_once(". ").map_or(t, |x| x.1).to_string()).collect::<Vec<_>>();
        let (a, b) = (steps(old), steps(new));
        list(&mut add, "Step", &a, &b);
        if a != b && a.iter().all(|x| b.contains(x)) && b.iter().all(|x| a.contains(x)) {
            add("Order of the steps".into(), a.join("\n"), b.join("\n"));
        }
    }
    add("Check".into(), old.check.clone(), new.check.clone());
    list(&mut add, "Problem", &old.problems, &new.problems);
    let known = |w: &Workflow| w.form.as_ref().map_or(String::new(), |f| format!("{} known{}", f.pages.len(), if f.finished { ", done to its end" } else { "" }));
    add("Pages of the form".into(), known(old), known(new));
    l
}

/// A version of the text, for the list below the editor. The newest first.
#[derive(Debug, Serialize)]
pub struct Version {
    n: i64,
    /// Seconds since 1970.
    t: i64,
    by: String,
    what: String,
    /// The first one that was kept.
    first: bool,
    changes: Vec<Changed>,
}

/// The last versions, each with its difference to the one before.
pub fn versions(rec: &Record, name: &str, limit: usize, site: Option<&Site>) -> Result<Vec<Version>, String> {
    let all = rec.versions_of(name, limit + 1)?;
    let read: Vec<Option<Workflow>> = all.iter().map(|v| workflows::parsed(&v.text).ok()).collect();
    let one = |(i, v): (usize, &crate::record::Text)| {
        let diff = read[i].as_ref().zip(read.get(i + 1).and_then(Option::as_ref)).map_or(vec![], |(new, old)| changes(old, new, site));
        Version { n: v.n, t: v.t, by: v.by.clone(), what: v.what.clone(), first: i + 1 == all.len(), changes: diff }
    };
    Ok(all.iter().enumerate().take(limit).map(one).collect())
}

/// How many of the last runs count for a card.
const RUNS: usize = 20;

/// A workflow in the list.
#[derive(Debug, Serialize)]
pub struct Card {
    name: String,
    title: String,
    when: String,
    state: &'static str,
    /// The site of a form, else empty.
    site: String,
    area: String,
    finished: bool,
    /// Why the file is not used. Empty = it is right.
    trouble: String,
    /// False = the file cannot be read, so it cannot be changed here.
    readable: bool,
    /// When the last run began, and how it ended: `finished`, `running`, or why it got stuck.
    last: i64,
    ended: String,
    /// Of the last runs: all, and those that came to their end.
    runs: usize,
    done: usize,
    /// The last request that it got wrong. Claude can do it again.
    wrong: String,
}

pub fn card(rec: &Record, (name, w, trouble): (String, Option<Workflow>, String)) -> Result<Card, String> {
    let runs = rec.history_of(&name, RUNS)?.runs;
    let over: Vec<_> = runs.iter().filter(|r| r.end > 0).collect();
    let ended = runs.first().map_or(String::new(), |r| match &r.stuck {
        Some(s) => s.why.clone(),
        None if r.end == 0 => "running".into(),
        None => "finished".into(),
    });
    let wrong = rec.last_wrong(&name)?;
    let (last, all, done) = (runs.first().map_or(0, |r| r.start), over.len(), over.iter().filter(|r| r.stuck.is_none()).count());
    let form = w.as_ref().and_then(|w| w.form.as_ref());
    let (site, finished) = (form.map(|f| f.site.clone()).unwrap_or_default(), form.is_none_or(|f| f.finished));
    let area = w.as_ref().map_or("", |w| w.area()).to_string();
    let (title, when, state) = w.as_ref().map_or((name.clone(), String::new(), "new"), |w| (w.title.clone(), w.when.clone(), w.state.word()));
    Ok(Card { name, title, when, state, site, area, finished, trouble, readable: w.is_some(), last, ended, runs: all, done, wrong })
}

/// A run that was started with the button: exactly this workflow, with these values. It stands in the
/// record, so a request that waits or goes on keeps it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Chosen {
    pub name: String,
    pub inputs: Vec<(String, String)>,
    /// By the names of the questions. An empty one = the owner took the saved answer out for this run.
    pub answers: Vec<(String, String)>,
}

impl Chosen {
    /// Puts the values in the order of the workflow. `Err` = what is missing.
    pub fn new(w: &Workflow, inputs: &[(String, String)], answers: &[(String, String)], v: &Vault) -> Result<Chosen, String> {
        let find = |l: &[(String, String)], n: &str| l.iter().find(|x| x.0 == n).map(|x| one_line(&v.hide(&x.1)));
        let inputs: Vec<_> = w.inputs.iter().map(|i| (i.name.clone(), find(inputs, &i.name).unwrap_or_default())).collect();
        if !inputs.is_empty() && inputs.iter().all(|i| i.1.is_empty()) {
            return Err("Write first what it is for.".into());
        }
        if let Some(f) = &w.form {
            let sites = crate::forms::sites_in(&inputs.iter().map(|i| i.1.as_str()).collect::<Vec<_>>().join(" "));
            if !sites.contains(&f.site.to_lowercase()) {
                return Err(format!("The address must be one of {}. This workflow is only for that site.", f.site));
            }
        }
        Ok(Chosen { name: w.name.clone(), inputs, answers: w.asks.iter().filter_map(|a| Some((a.name.clone(), find(answers, &a.name)?))).collect() })
    }

    /// The request, as the model and the history have it.
    pub fn request(&self, title: &str) -> String {
        let title = title.trim_end_matches(['.', ':']);
        match &self.inputs[..] {
            [] => title.into(),
            [(_, one)] => format!("{title}: {one}"),
            l => format!("{title}{}", l.iter().filter(|i| !i.1.is_empty()).map(|(k, t)| format!("\n{}: {t}", k.replace('_', " "))).collect::<String>()),
        }
    }

    /// Only what the owner typed for this run. The guards go by this, not by a text of the workflow.
    pub fn typed(&self) -> String {
        self.inputs.iter().map(|i| i.1.as_str()).collect::<Vec<_>>().join("\n")
    }
}
