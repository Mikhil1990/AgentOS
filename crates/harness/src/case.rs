//! Typed model of one test case (spec: training/vocab/06-case-schema.md).
//!
//! Every struct rejects unknown fields, so a typo in a case file is a load error.
//! Dates stay text: the YAML reader gives `2026-12-01` as a string, and the renderer writes it as is.

use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};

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

// ---------- state (03) ----------

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub time: String,
    pub user: User,
    #[serde(default)]
    pub active: OrNone<Active>,
    #[serde(default)]
    pub windows: Vec<Window>,
    #[serde(default)]
    pub recent_files: Vec<RecentFile>,
    #[serde(default)]
    pub selection: OrNone<Selection>,
    #[serde(default)]
    pub pending: Vec<Pending>,
    #[serde(default)]
    pub last_actions: Vec<LastAction>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct User {
    pub name: String,
    pub home: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Active {
    pub h: String,
    pub app: String,
    pub title: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub h: String,
    pub app: String,
    pub title: String,
    pub ws: u32,
    #[serde(default)]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecentFile {
    pub h: String,
    pub path: String,
    pub modified: String,
    #[serde(default)]
    pub open_in: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Selection {
    Handles(Vec<String>),
    Text(SelectedText),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SelectedText {
    pub text: String,
    pub window: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub h: String,
    pub action: String,
    pub detail: String,
    pub asked: String,
}

/// One line of `last actions`: an agent action, or a user action (`{t, who: user, text}`).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum LastAction {
    Agent(AgentAction),
    User(UserAction),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAction {
    pub t: String,
    pub who: String,
    pub action: String,
    #[serde(default)]
    pub args: Ordered<Scalar>,
    pub result: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UserAction {
    pub t: String,
    pub who: String,
    pub text: String,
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

/// An OS result, or a late result after approval (02). Absent fields are left out.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub changed: Option<String>,
    #[serde(default)]
    pub undo: Option<String>,
    #[serde(default)]
    pub data: Option<Data>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub more: Option<u32>,
    #[serde(default)]
    pub approval: Option<String>,
    /// `auto` = the fixed template from 01 for the error code.
    #[serde(default)]
    pub hint: Option<String>,
    /// Late results only: the action the approval was for.
    #[serde(default, rename = "for")]
    pub for_action: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Data {
    /// Rows of a read action; keys in the order of the case file, `h` first when present.
    Rows(Vec<Ordered<Scalar>>),
    /// `tools.find`: the tools it returns.
    Tools(ToolList),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolList {
    pub tools: Vec<String>,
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


/// A state section that may be the word `none` or left out (03 renders both as `none`).
#[derive(Debug, Clone, Default)]
pub enum OrNone<T> {
    Some(T),
    #[default]
    None,
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OrNone<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw<T> {
            Word(String),
            Value(T),
        }
        match Raw::<T>::deserialize(d)? {
            Raw::Word(w) if w == "none" => Ok(OrNone::None),
            Raw::Word(w) => Err(de::Error::custom(format!("expected `none` or a value, found `{w}`"))),
            Raw::Value(v) => Ok(OrNone::Some(v)),
        }
    }
}

impl<T: Serialize> Serialize for OrNone<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            OrNone::Some(v) => v.serialize(s),
            OrNone::None => s.serialize_str("none"),
        }
    }
}

/// A scalar value in a data row or in `last_actions` args.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Scalar {
    Bool(bool),
    Int(i64),
    Text(String),
}

impl fmt::Display for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scalar::Bool(b) => write!(f, "{b}"),
            Scalar::Int(i) => write!(f, "{i}"),
            Scalar::Text(t) => f.write_str(t),
        }
    }
}

/// A map that keeps the key order of the case file (arguments and row keys render in this order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ordered<V>(pub Vec<(String, V)>);

impl<V> Default for Ordered<V> {
    fn default() -> Self {
        Ordered(Vec::new())
    }
}


impl<V> Ordered<V> {
    pub fn get(&self, key: &str) -> Option<&V> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Ordered<V> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V_<V>(PhantomData<V>);
        impl<'de, V: Deserialize<'de>> Visitor<'de> for V_<V> {
            type Value = Ordered<V>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a mapping")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Self::Value, A::Error> {
                let mut out: Vec<(String, V)> = Vec::new();
                while let Some((k, v)) = m.next_entry::<String, V>()? {
                    if out.iter().any(|(seen, _)| *seen == k) {
                        return Err(de::Error::custom(format!("key `{k}` appears twice")));
                    }
                    out.push((k, v));
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_map(V_(PhantomData))
    }
}

impl<V: Serialize> Serialize for Ordered<V> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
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
