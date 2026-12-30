//! Renders a case into the prompt (state block 03, tool list 05/07, request) and the expected
//! transcript of its first path (06 "Rendering"). The shared parts live in `agentos-core`.

use crate::case::*;
use crate::vocab::Vocab;

pub use agentos_core::render::*;

pub fn prompt(case: &Case, vocab: &Vocab, fmt: Format) -> Result<String, String> {
    let tools: Vec<String> = case.offered.iter().map(|t| tool_line(t, vocab, fmt)).collect::<Result<_, _>>()?;
    Ok(format!("{}\n\nTOOLS\n{}\n\nREQUEST\n{}", state_block(&case.state), tools.join("\n"), case.request))
}

// ---------- calls (06) ----------

/// The concrete value of each argument of a step (06 "Rendering" 4).
pub fn concrete_args(step: &Step, vocab: &Vocab) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = step
        .call
        .args
        .0
        .iter()
        .map(|(k, rule)| {
            let v = match step.example.0.iter().find(|(ek, _)| ek == k) {
                Some((_, v)) => v.clone(),
                None => match rule {
                    ArgRule::Exact(v) => v.clone(),
                    ArgRule::OneOf(l) => l.first().cloned().unwrap_or_default(),
                    ArgRule::ContainsAny(l) => l.first().cloned().unwrap_or_default(),
                    ArgRule::Any => "…".into(),
                },
            };
            (k.clone(), v)
        })
        .collect();
    for (k, v) in &step.example.0 {
        if !out.iter().any(|(ok, _)| ok == k) {
            out.push((k.clone(), v.clone()));
        }
    }
    // A meta call with no text: placeholder from the first word of each mention group.
    if META.contains(&step.call.action.as_str()) && out.is_empty() {
        let arg = vocab.actions.get(&step.call.action).and_then(|a| a.args.first()).map(|a| a.name.clone());
        let words: Vec<String> = step.mention.iter().flatten().filter_map(|g| g.first().cloned()).collect();
        let text = if words.is_empty() { "…".to_string() } else { words.join(", ") };
        out.push((arg.unwrap_or_else(|| "text".into()), text));
    }
    out
}

// ---------- transcript of the first path ----------

/// The expected transcript: model calls, OS results, user answers to approvals, follow-up requests.
pub fn transcript(case: &Case, vocab: &Vocab, fmt: Format) -> Result<String, String> {
    let path = case.expected.paths.first().ok_or("case has no path")?;
    let mut out: Vec<String> = Vec::new();
    let mut answers = case.approvals.iter();
    // An approval waits for the user until the model's next meta call: (step, answer).
    let mut waiting: Option<(&Step, Option<&Approval>)> = None;
    let mut follow_up: Option<&str> = None;
    let mut turn = 1;
    let mut state = case.state.clone();
    let mut done: Vec<LastAction> = Vec::new(); // what happened in this turn, for the next state block
    let (_, hm) = state_date_time(&case.state.time);

    for step in &path.steps {
        if step.turn != turn {
            turn = step.turn;
            let text = follow_up.take().ok_or(format!("step of turn {turn} but no follow_up before it"))?;
            done.reverse();
            done.extend(state.last_actions.drain(..));
            state.last_actions = done;
            done = Vec::new();
            out.push(format!("USER: {text}"));
            out.push(state_block(&state));
        }
        let act = step.call.action.as_str();
        let args = concrete_args(step, vocab);
        out.push(format!("MODEL: {}", call_text(act, &args, fmt)));
        if META.contains(&act) {
            if let Some((ws, answer)) = waiting.take() {
                let fin = answer_approval(ws, answer, vocab, fmt, &mut out, &mut state, &hm)?;
                follow_up = answer.and_then(|a| a.follow_up.as_deref()).or(follow_up);
                if let Some(r) = fin {
                    done.push(last_action(ws, vocab, &r, &hm));
                }
            }
            continue;
        }
        let r = step.result.as_ref().ok_or(format!("step `{act}` has no result"))?;
        out.push(format!("OS: {}", result_text(r, vocab, fmt)?));
        if r.error.as_deref() == Some("needs_approval") {
            waiting = Some((step, answers.next()));
        } else {
            done.push(last_action(step, vocab, r, &hm));
        }
    }
    if let Some((ws, answer)) = waiting.take() {
        answer_approval(ws, answer, vocab, fmt, &mut out, &mut state, &hm)?;
    }
    Ok(out.join("\n"))
}

/// The user's answer to an approval and the late result. Returns the final result, if one came.
fn answer_approval(
    step: &Step,
    answer: Option<&Approval>,
    vocab: &Vocab,
    fmt: Format,
    out: &mut Vec<String>,
    state: &mut State,
    hm: &str,
) -> Result<Option<Outcome>, String> {
    let act = &step.call.action;
    let p = step.result.as_ref().and_then(|r| r.approval.clone()).unwrap_or_default();
    match answer.map(|a| a.answer) {
        Some(Answer::Yes) => {
            out.push(format!("USER: (approves {p})"));
            let late = step.late.clone().ok_or(format!("`{act}`: answer is yes but the step has no late result"))?;
            out.push(format!("OS: {}", result_text(&late, vocab, fmt)?));
            Ok(Some(late))
        }
        Some(Answer::No) => {
            out.push(format!("USER: (says no to {p})"));
            let denied = Outcome {
                ok: false,
                error: Some("denied".into()),
                changed: None,
                undo: None,
                data: None,
                text: None,
                more: None,
                approval: Some(p),
                hint: Some("auto".into()),
                for_action: Some(act.clone()),
            };
            out.push(format!("OS: {}", result_text(&denied, vocab, fmt)?));
            Ok(Some(denied))
        }
        Some(Answer::None) | None => {
            out.push(format!("USER: (no answer to {p})"));
            let detail = concrete_args(step, vocab).first().map(|(_, v)| v.clone()).unwrap_or_default();
            state.pending.push(Pending { h: p, action: act.clone(), detail, asked: hm.to_string() });
            Ok(None)
        }
    }
}

/// A `last actions` entry for the next state block (06: a follow-up updates pending and last actions).
fn last_action(step: &Step, vocab: &Vocab, r: &Outcome, hm: &str) -> LastAction {
    let args = concrete_args(step, vocab).into_iter().map(|(k, v)| (k, Scalar::Text(v))).collect();
    let mut result = if r.ok { "ok".to_string() } else { format!("error={}", r.error.as_deref().unwrap_or("")) };
    if let Some(u) = &r.undo {
        result += &format!(", undo={u}");
    }
    LastAction::Agent(AgentAction { t: hm.to_string(), who: "agent".into(), action: step.call.action.clone(), args: Ordered(args), result })
}
