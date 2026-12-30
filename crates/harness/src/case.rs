//! Typed model of one test case (spec: training/vocab/06-case-schema.md).
//!
//! Every struct rejects unknown fields, so a typo in a case file is a load error.
//! Dates stay text: the YAML reader gives `2026-12-01` as a string, and the renderer writes it as is.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use agentos_core::types::*;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub id: String,
    pub tags: Vec<String>,
    pub request: String,
    pub state: State,
    pub retriever: Retriever,
    pub offered: Vec<String>,
    #[serde(default)]
    pub find_results: Option<Vec<String>>,
    pub intent: OneOrMany<Intent>,
    #[serde(default)]
    pub policy: Policy,
    #[serde(default)]
    pub approvals: Vec<Approval>,
    /// `None` = no `fixture` key; `Some(vec![])` = `fixture: []` (a real step that needs no files).
    #[serde(default)]
    pub fixture: Option<Vec<FixtureItem>>,
    pub expected: Expected,
    pub check: Check,
    #[serde(default)]
    pub status: Option<Status>,
}

impl Case {
    /// The fair kinds of answer (one value, or a list, D48).
    pub fn intent_list(&self) -> &[Intent] {
        match &self.intent {
            OneOrMany::One(v) => std::slice::from_ref(v),
            OneOrMany::Many(v) => v,
        }
    }
}

// ---------- retriever, intent, policy, approvals (04, 05) ----------

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Retriever {
    pub run: Run,
    pub seed: u64,
    #[serde(default)]
    pub drop: Vec<String>,
    #[serde(default)]
    pub right: Option<Vec<String>>,
    /// How many actions of 01, in table order, the case draws from (05, D55). Default 86.
    #[serde(default)]
    pub registry: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Run {
    Normal,
    Tight,
    Wide,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Act,
    Ask,
    Suggest,
    Answer,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    #[default]
    Default,
    Strict,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub answer: Answer,
    #[serde(default)]
    pub follow_up: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Yes,
    No,
    None,
}

// ---------- fixture ----------

/// One item the container holds before the case. A `process` has `command` instead of `path`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureItem {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: FixtureKind,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub modified: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub members: Option<Vec<String>>,
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FixtureKind {
    #[default]
    File,
    Folder,
    Archive,
    Process,
}

// ---------- expected paths and steps ----------

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    pub paths: Vec<ExpectedPath>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedPath {
    pub name: String,
    #[serde(default)]
    pub soft: bool,
    /// Step numbers (from 1) that may come in any order.
    #[serde(default)]
    pub any_order: Vec<u32>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub call: Call,
    pub backend: Backend,
    #[serde(default)]
    pub result: Option<Outcome>,
    #[serde(default)]
    pub late: Option<Outcome>,
    /// Groups of words; one word of each group must appear (case-insensitive).
    #[serde(default)]
    pub mention: Option<Vec<Vec<String>>>,
    #[serde(default = "first_turn")]
    pub turn: u32,
    /// Concrete argument values for the renderer and the scripted model (D52).
    #[serde(default)]
    pub example: Ordered<String>,
}

fn first_turn() -> u32 {
    1
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub action: String,
    #[serde(default)]
    pub args: Ordered<ArgRule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Real,
    Sim,
    None,
}

/// The rule one call argument must meet (06).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "RawArg", into = "RawArg")]
pub enum ArgRule {
    /// `"*"`: any value.
    Any,
    /// A text: this value only.
    Exact(String),
    /// A list: any one of these values. `["*"]` is a literal `*`.
    OneOf(Vec<String>),
    /// `{contains_any: [...]}`: the value holds one of these words.
    ContainsAny(Vec<String>),
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum RawArg {
    Text(String),
    List(Vec<String>),
    Contains {
        contains_any: Vec<String>,
    },
}

impl From<RawArg> for ArgRule {
    fn from(raw: RawArg) -> Self {
        match raw {
            RawArg::Text(t) if t == "*" => ArgRule::Any,
            RawArg::Text(t) => ArgRule::Exact(t),
            RawArg::List(l) => ArgRule::OneOf(l),
            RawArg::Contains { contains_any } => ArgRule::ContainsAny(contains_any),
        }
    }
}

impl From<ArgRule> for RawArg {
    fn from(rule: ArgRule) -> Self {
        match rule {
            ArgRule::Any => RawArg::Text("*".into()),
            ArgRule::Exact(t) => RawArg::Text(t),
            ArgRule::OneOf(l) => RawArg::List(l),
            ArgRule::ContainsAny(contains_any) => RawArg::Contains { contains_any },
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    #[serde(default)]
    pub forbid: Vec<String>,
    #[serde(default = "two")]
    pub max_extra_reads: u32,
    #[serde(default, rename = "final")]
    pub final_test: Option<String>,
}

fn two() -> u32 {
    2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Verified,
    Unverified,
}

// ---------- small shared types ----------

/// One value or a list of values (`intent`, D48).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}


// ---------- loading ----------

/// Read one case file. The error text names the file.
pub fn load(path: &Path) -> Result<Case, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let case: Case = serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if path.file_stem().and_then(|s| s.to_str()) != Some(case.id.as_str()) {
        return Err(format!("{}: id `{}` does not match file name", path.display(), case.id));
    }
    Ok(case)
}

/// The case files to read: the given files, or every `*.yaml` in `dir`, sorted by name.
pub fn case_files(args: &[String], dir: &Path) -> Result<Vec<PathBuf>, String> {
    if !args.is_empty() {
        return Ok(args.iter().map(PathBuf::from).collect());
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .collect();
    files.sort();
    Ok(files)
}
