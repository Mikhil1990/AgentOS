//! Reads the action vocabulary (01) and the about texts (07) from the Markdown specs at run time,
//! so the specs stay the one source. Checks that both name the same actions and that each about
//! text ends with the kind note 01 gives (07 rules).

use std::collections::BTreeMap;
use std::path::Path;

pub const VOCAB_DIR: &str = "training/vocab";
/// Registry size of the cases built before D55 (05, `registry`).
pub const BASE_REGISTRY: usize = 86;

#[derive(Debug, Clone)]
pub struct Arg {
    pub name: String,
    pub optional: bool,
    /// A closed value list from 01 (`settings.set key`: the settings keys).
    pub closed: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct Action {
    pub args: Vec<Arg>,
    pub kind: String,
    pub undo: String,
    pub run: String,
    pub about: String,
    /// Row number in 01 (0-based, table order), for the `registry` of a case (05).
    pub order: usize,
}

#[derive(Debug)]
pub struct Vocab {
    pub actions: BTreeMap<String, Action>,
    /// Fixed hint texts by error code (`needs_approval`, `denied`, `bad_call`).
    pub fixed_hints: BTreeMap<String, String>,
}

/// How a resource argument is shown (01, "Resource arguments").
pub fn resource_hint(arg: &str) -> Option<&'static str> {
    match arg {
        "file" | "source" | "dest" | "folder" | "path" => Some("handle or path"),
        "undo_id" | "approval" | "element" | "message" | "reply_to" | "event" | "reminder" | "note" | "item" | "tab" | "session" => {
            Some("handle")
        }
        "app" | "window" | "process" | "disk" | "network" | "service" | "contact" | "device" | "printer" => {
            Some("handle or name")
        }
        _ => None,
    }
}

impl Vocab {
    pub fn load(dir: &Path) -> Result<Vocab, String> {
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{f}: {e}"));
        Vocab::from_texts(&read("01-action-vocabulary.md")?, &read("07-about-texts.md")?)
    }

    /// The vocabulary from the text of 01 and 07.
    pub fn from_texts(v01: &str, v07: &str) -> Result<Vocab, String> {
        let actions_part = section(v01, "## Actions", "### Settings keys")?;
        let keys_part = section(v01, "### Settings keys", "### Handle prefixes")?;
        let errors_part = section(v01, "## Error codes", "\nRules:")?;
        let about_part = section(v07, "## Table", "\u{0}")?;

        let keys: Vec<String> = table_rows(keys_part).filter_map(|c| code(&c[0])).collect();
        let mut about = BTreeMap::new();
        for c in table_rows(about_part) {
            if let Some(name) = code(&c[0]) {
                about.insert(name, c[1].clone());
            }
        }

        let mut actions = BTreeMap::new();
        for c in table_rows(actions_part) {
            let Some(name) = code(&c[0]) else { continue };
            if c.len() < 6 {
                return Err(format!("01: row `{name}` has {} cells, needs 6", c.len()));
            }
            let mut args = parse_args(&c[1]);
            if name == "settings.set" {
                if let Some(a) = args.iter_mut().find(|a| a.name == "key") {
                    a.closed = Some(keys.clone());
                }
            }
            let about = about.remove(&name).ok_or(format!("07 has no about text for `{name}`"))?;
            let act = Action { args, kind: c[2].clone(), undo: c[3].clone(), run: c[4].clone(), about, order: actions.len() };
            let note = kind_note(&act);
            if !act.about.ends_with(note) {
                return Err(format!("07: about of `{name}` must end with `{note}`"));
            }
            if act.about.split_whitespace().count() > 20 {
                return Err(format!("07: about of `{name}` has more than 20 words"));
            }
            actions.insert(name, act);
        }
        if let Some(extra) = about.keys().next() {
            return Err(format!("07 has an about text for `{extra}`, which 01 does not list"));
        }

        let mut fixed_hints = BTreeMap::new();
        for c in table_rows(errors_part) {
            if let (Some(code_), Some(fixed)) = (code(&c[0]), c.get(2).and_then(|t| t.strip_prefix("Fixed: `"))) {
                fixed_hints.insert(code_, fixed.trim_end_matches('`').to_string());
            }
        }
        for need in ["needs_approval", "denied"] {
            if !fixed_hints.contains_key(need) {
                return Err(format!("01: no fixed hint for `{need}`"));
            }
        }
        Ok(Vocab { actions, fixed_hints })
    }
}

/// The kind note an about text ends with (07): from Kind and Undo of 01.
pub fn kind_note(a: &Action) -> &'static str {
    let undo_yes = a.undo.starts_with("yes") && !a.undo.contains("files only");
    if a.kind == "read" || a.kind == "none" {
        "Read only."
    } else if undo_yes {
        "Changes state; undo available."
    } else if a.kind.starts_with("change") {
        "Changes state."
    } else {
        "Hard to undo."
    }
}

fn section<'a>(text: &'a str, start: &str, end: &str) -> Result<&'a str, String> {
    let from = text.find(start).ok_or(format!("spec has no `{start}`"))? + start.len();
    let rest = &text[from..];
    Ok(&rest[..rest.find(end).unwrap_or(rest.len())])
}

/// Cells of each Markdown table row (`\|` is a literal bar, not a cell border).
fn table_rows(part: &str) -> impl Iterator<Item = Vec<String>> + '_ {
    part.lines().filter(|l| l.starts_with("| `")).map(|l| {
        let inner = l.trim().trim_start_matches('|').trim_end_matches('|');
        let mut cells = vec![String::new()];
        let mut chars = inner.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' if chars.peek() == Some(&'|') => {
                    cells.last_mut().unwrap().push('|');
                    chars.next();
                }
                '|' => cells.push(String::new()),
                _ => cells.last_mut().unwrap().push(ch),
            }
        }
        cells.into_iter().map(|c| c.trim().to_string()).collect()
    })
}

/// `` `name` `` → `name`.
fn code(cell: &str) -> Option<String> {
    let inner = cell.strip_prefix('`')?;
    Some(inner[..inner.find('`')?].to_string())
}

/// The Arguments cell of 01: `` `query` (`*` = ...), `folder?`, `type?` (any, document) ``.
fn parse_args(cell: &str) -> Vec<Arg> {
    let mut out = Vec::new();
    let mut rest = cell;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else { break };
        let raw = &after[..end];
        rest = &after[end + 1..];
        let note = rest.strip_prefix(" (").map(|r| {
            let close = matching_paren(r);
            let n = &r[..close];
            rest = &r[(close + 1).min(r.len())..];
            n
        });
        let name = raw.trim_end_matches('?');
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            continue;
        }
        let closed = note.and_then(|n| {
            let items: Vec<String> = n.split(',').map(|s| s.trim().to_string()).collect();
            let closed_word = |s: &String| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.".contains(c));
            (items.iter().all(closed_word) && !n.contains("default")).then_some(items)
        });
        out.push(Arg { name: name.to_string(), optional: raw.ends_with('?'), closed });
    }
    out
}

fn matching_paren(s: &str) -> usize {
    let mut depth = 1;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    s.len()
}
