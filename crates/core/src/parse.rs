//! Reads a model turn: finds `<call>…</call>` and parses it in format A (key=value) or B (JSON-style) (02).
//! Then checks it against the offered tools and 01: `unknown_tool`, `invalid_arg`, or a call to match.

use serde::Deserialize;

use crate::types::{Ordered, Scalar};
use crate::render::Format;
use crate::vocab::Vocab;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub action: String,
    pub args: Vec<(String, String)>,
}

/// Why a readable call is refused: the error code and hint of its result.
pub struct Refused {
    pub error: &'static str,
    pub hint: Option<String>,
}

/// The call in a model turn, or `None` when it cannot be read (`bad_call`).
pub fn parse(turn: &str, fmt: Format) -> Option<Call> {
    let start = turn.find("<call>")? + "<call>".len();
    let inner = turn[start..][..turn[start..].find("</call>")?].trim();
    match fmt {
        Format::A => parse_a(inner),
        Format::B => parse_b(inner),
    }
}

fn parse_a(s: &str) -> Option<Call> {
    let (action, mut rest) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    if !is_action_name(action) {
        return None;
    }
    let mut args: Vec<(String, String)> = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let eq = rest.find('=')?;
        let key = &rest[..eq];
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            return None;
        }
        rest = &rest[eq + 1..];
        let value = if let Some(q) = rest.strip_prefix('"') {
            let mut v = String::new();
            let mut chars = q.char_indices();
            let mut end = None;
            while let Some((i, c)) = chars.next() {
                match c {
                    '"' => {
                        end = Some(i + 1);
                        break;
                    }
                    '\\' => match chars.next()?.1 {
                        'n' => v.push('\n'),
                        '"' => v.push('"'),
                        '\\' => v.push('\\'),
                        other => {
                            v.push('\\');
                            v.push(other);
                        }
                    },
                    c => v.push(c),
                }
            }
            rest = &q[end?..];
            if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
                return None;
            }
            v
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let v = rest[..end].to_string();
            rest = &rest[end..];
            v
        };
        if args.iter().any(|(k, _)| k == key) {
            return None;
        }
        args.push((key.to_string(), value));
    }
    Some(Call { action: action.to_string(), args })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawB {
    action: String,
    #[serde(default)]
    args: Ordered<Scalar>,
}

fn parse_b(s: &str) -> Option<Call> {
    if !s.starts_with('{') || !s.ends_with('}') {
        return None;
    }
    // JSON is read with the YAML reader (a JSON object is YAML flow); D49 allows no other crate.
    let raw: RawB = serde_saphyr::from_str(s).ok()?;
    if !is_action_name(&raw.action) {
        return None;
    }
    Some(Call { action: raw.action, args: raw.args.0.into_iter().map(|(k, v)| (k, v.to_string())).collect() })
}

fn is_action_name(a: &str) -> bool {
    !a.is_empty() && a.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_')
}

/// Check a readable call against the offered tools and 01.
pub fn check(call: &Call, vocab: &Vocab, offered: &[String]) -> Result<(), Refused> {
    let Some(act) = vocab.actions.get(&call.action).filter(|_| offered.contains(&call.action)) else {
        return Err(Refused {
            error: "unknown_tool",
            hint: Some(format!("{} is not in your tool list. Use a listed tool, or tools.find.", call.action)),
        });
    };
    for (k, v) in &call.args {
        let Some(spec) = act.args.iter().find(|a| &a.name == k) else {
            let names: Vec<&str> = act.args.iter().map(|a| a.name.as_str()).collect();
            return Err(Refused { error: "invalid_arg", hint: Some(format!("argument must be one of: {}.", names.join(", "))) });
        };
        if let Some(closed) = &spec.closed {
            if !closed.contains(v) {
                return Err(Refused { error: "invalid_arg", hint: Some(format!("{k} must be one of: {}.", closed.join(", "))) });
            }
        }
    }
    // A missing required argument: no hint (01 has no template for it; any code may come without one).
    if act.args.iter().any(|a| !a.optional && !call.args.iter().any(|(k, _)| *k == a.name)) {
        return Err(Refused { error: "invalid_arg", hint: None });
    }
    Ok(())
}
