//! What the store holds. Field names are part of the protocol (`docs/protocol.md`).

use serde::{Deserialize, Serialize};

use crate::Fail;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    Agent,
    Person,
}

/// How a secret is protected, from loosest to strictest (D35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Open,
    Session,
    Always,
}

impl Level {
    pub fn words(self) -> &'static str {
        match self {
            Self::Open => "no prompt",
            Self::Session => "once per session",
            Self::Always => "always ask",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleKind {
    Block,
    Ask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: u32,
    pub kind: RuleKind,
    pub text: String,
    pub by: Who,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub root: String,
    #[serde(default)]
    pub main_root: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GrantKind {
    Path,
    Repo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub name: String,
    pub key: String,
    pub kind: GrantKind,
    pub at: u64,
}

/// Everything about a secret except its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub name: String,
    pub base: String,
    pub description: String,
    pub home: String,
    pub created_at: u64,
    pub by: Who,
    pub described_by: Who,
    pub level: Level,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub programs: Vec<String>,
}

/// A copy of a value's key that one lock can open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedKey {
    pub lock: String,
    pub sealed: String,
}

/// A value sealed with its own random key, and the ways to that key. Base64 text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SealedValue {
    pub value: String,
    /// The key itself, only for a secret with no prompt: the signed helper alone can read the store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_key: Option<String>,
    pub locked_keys: Vec<LockedKey>,
}

impl std::fmt::Debug for SealedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SealedValue")
            .field("locked_keys", &self.locked_keys.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub meta: Meta,
    pub sealed: SealedValue,
}

/// A secret as the plugin sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    #[serde(flatten)]
    pub meta: Meta,
    pub locks: Vec<String>,
}

impl Entry {
    /// The ids of the locks that open it.
    pub fn locks(&self) -> Vec<String> {
        let keys = self.sealed.locked_keys.iter();
        keys.map(|k| k.lock.clone()).collect()
    }

    pub fn view(&self) -> View {
        View {
            meta: self.meta.clone(),
            locks: self.locks(),
        }
    }
}

pub const STORE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub version: u32,
    pub secrets: Vec<Entry>,
    pub grants: Vec<Grant>,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            secrets: Vec::new(),
            grants: Vec::new(),
        }
    }
}

impl Data {
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.secrets.iter().find(|s| s.meta.name == name)
    }

    pub fn entry(&self, name: &str) -> Result<&Entry, Fail> {
        self.find(name).ok_or_else(|| Fail::unknown(name))
    }
}

/// A Claude Code process: its id and start time, so a reused process id is a different session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Session {
    pub pid: u32,
    pub started: u64,
}
