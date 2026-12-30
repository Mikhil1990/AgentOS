//! The state summary (03) and result (02) types, shared by the harness and the agent service.
//! Dates stay text; maps keep their key order.

use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};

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

// ---------- results (02) ----------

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

// ---------- small shared types ----------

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
