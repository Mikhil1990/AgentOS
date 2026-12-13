//! Verify run: replays every accepted path of a case with real steps, compares each live result of
//! a `real` step with the one recorded in the case, and sets `status:` (06).
//!
//! Comparison rules: times and sizes are ignored (06), and so are `cpu` and `memory` (they change from
//! second to second). `system.get` rows are compared by keys only: their values are facts of the machine.
//! A recorded result without `hint` accepts any live hint (D35: some failures carry none).

use std::path::Path;

use crate::case::{Backend, Case, Data, Outcome, Status};
use crate::play::{self, Compared};
use crate::render::Format;
use crate::vocab::Vocab;

const IGNORED_KEYS: [&str; 4] = ["size", "modified", "cpu", "memory"];

/// Whether a case needs a status: a `real` step other than `tools.find` (06).
pub fn has_real_steps(case: &Case) -> bool {
    case.expected.paths.iter().flat_map(|p| &p.steps).any(|s| s.backend == Backend::Real && s.call.action != "tools.find")
}

/// Differences between the recorded and the live result, in words. Empty = they match.
pub fn compare(c: &Compared, vocab: &Vocab) -> Vec<String> {
    let (r, l) = (&c.recorded, &c.live);
    let mut d = Vec::new();
    if r.ok != l.ok {
        d.push(format!("ok: recorded {}, live {}", r.ok, l.ok));
    }
    for (name, a, b) in [
        ("error", &r.error, &l.error),
        ("changed", &r.changed, &l.changed),
        ("undo", &r.undo, &l.undo),
        ("approval", &r.approval, &l.approval),
        ("for", &r.for_action, &l.for_action),
        ("text", &r.text, &l.text),
    ] {
        if a != b {
            d.push(format!("{name}: recorded {a:?}, live {b:?}"));
        }
    }
    if r.more != l.more {
        d.push(format!("more: recorded {:?}, live {:?}", r.more, l.more));
    }
    let hint = |o: &Outcome| match o.hint.as_deref() {
        Some("auto") => o.error.as_deref().and_then(|e| vocab.fixed_hints.get(e)).cloned(),
        h => h.map(str::to_string),
    };
    if r.hint.is_some() && hint(r) != hint(l) {
        d.push(format!("hint: recorded {:?}, live {:?}", hint(r), hint(l)));
    }
    match (&r.data, &l.data) {
        (None, None) => {}
        (Some(Data::Tools(a)), Some(Data::Tools(b))) if a.tools == b.tools => {}
        (Some(Data::Rows(a)), Some(Data::Rows(b))) => {
            if a.len() != b.len() {
                d.push(format!("data: recorded {} rows, live {}", a.len(), b.len()));
            }
            let keys_only = c.action == "system.get";
            for (i, (ra, rb)) in a.iter().zip(b).enumerate() {
                let ka: Vec<&str> = ra.0.iter().map(|(k, _)| k.as_str()).collect();
                let kb: Vec<&str> = rb.0.iter().map(|(k, _)| k.as_str()).collect();
                if ka != kb {
                    d.push(format!("data row {}: keys recorded {ka:?}, live {kb:?}", i + 1));
                    continue;
                }
                if keys_only {
                    continue;
                }
                for ((k, va), (_, vb)) in ra.0.iter().zip(&rb.0) {
                    if !IGNORED_KEYS.contains(&k.as_str()) && va.to_string() != vb.to_string() {
                        d.push(format!("data row {} {k}: recorded {va}, live {vb}", i + 1));
                    }
                }
            }
        }
        _ => d.push("data: recorded and live differ in kind".into()),
    }
    d
}

pub struct Verdict {
    pub id: String,
    pub verified: bool,
    pub problems: Vec<String>,
}

/// Replay every accepted path in a fresh container; collect every difference and every failed score.
pub fn verify_case(case: &Case, vocab: &Vocab, fmt: Format) -> Result<Verdict, String> {
    let mut problems = Vec::new();
    for (i, path) in case.expected.paths.iter().enumerate() {
        let mut model = play::Replay::new(case, vocab, fmt, i);
        let rep = play::play_case(case, vocab, fmt, &mut model)?;
        if !rep.passed() {
            problems.extend(rep.misses.iter().map(|m| format!("path `{}`: {m}", path.name)));
        }
        for c in &rep.compared {
            problems.extend(compare(c, vocab).into_iter().map(|x| format!("path `{}` {}: {x}", path.name, c.label)));
        }
    }
    Ok(Verdict { id: case.id.clone(), verified: problems.is_empty(), problems })
}

/// Change the one `status:` line of the case file, and nothing else (D49).
pub fn write_status(file: &Path, case: &Case, verified: bool) -> Result<bool, String> {
    let want = if verified { Status::Verified } else { Status::Unverified };
    if case.status == Some(want) {
        return Ok(false);
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (from, to) = if verified { ("status: unverified\n", "status: verified\n") } else { ("status: verified\n", "status: unverified\n") };
    if text.matches(from).count() != 1 {
        return Err(format!("{}: expected exactly one `{}` line", file.display(), from.trim()));
    }
    std::fs::write(file, text.replacen(from, to, 1)).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(true)
}
