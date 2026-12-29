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

impl RuleKind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Ask => "ask",
        }
    }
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

/// A key of ours in the store. It never shows in a message.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key(pub String);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// A program of the person's own that checks commands too (D79).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsideChecker {
    pub name: String,
    pub path: String,
    /// The fingerprint of the file the person trusts. Another file is not trusted (D88).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkers {
    /// Without one, layer 2 decides alone (D17).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jev_key: Option<Key>,
    #[serde(default)]
    pub programs: Vec<OutsideChecker>,
}

/// The checkers as a client sees them, with the files as they are now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckersView {
    pub jev: bool,
    pub programs: Vec<OutsideView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutsideView {
    pub name: String,
    pub path: String,
    pub is_trusted: bool,
}

impl Checkers {
    /// `fingerprint`: that of a file now. Trust holds for the file the person saw, not for its name (D88).
    pub fn view(&self, fingerprint: impl Fn(&str) -> Option<String>) -> CheckersView {
        CheckersView {
            jev: self.jev_key.is_some(),
            programs: self
                .programs
                .iter()
                .map(|p| OutsideView {
                    name: p.name.clone(),
                    path: p.path.clone(),
                    is_trusted: p.trusted.is_some() && p.trusted == fingerprint(&p.path),
                })
                .collect(),
        }
    }
}

/// The highest one this program reads. A store keeps the lowest number that holds what it has, so that an older helper
/// still opens a store it understands and refuses one it would change without a word.
pub const STORE_VERSION: u32 = 3;
pub const STORE_VERSION_BEFORE_PAGE: u32 = 2;
pub const STORE_VERSION_BEFORE_CHECKERS: u32 = 1;

/// Where questions are asked first (D148). The person chooses; the core never guesses. A question that needs more than
/// the chosen place can give still goes to one that can.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    #[default]
    Mac,
    Page,
}

/// A passkey that may pair a page's tab (D149, D151). Only its public key is kept: it is given once, when it is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PagePasskey {
    /// The credential id, base64url.
    pub id: String,
    /// SubjectPublicKeyInfo, base64url.
    pub public_key: String,
    pub added: u64,
}

/// The page's settings: which place asks first, and the passkeys that may pair its tabs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSettings {
    #[serde(default)]
    pub place: Place,
    #[serde(default)]
    pub passkeys: Vec<PagePasskey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Data {
    pub version: u32,
    pub secrets: Vec<Entry>,
    pub grants: Vec<Grant>,
    #[serde(default)]
    pub checkers: Checkers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_key: Option<Key>,
    #[serde(default, skip_serializing_if = "PageSettings::is_unset")]
    pub page: PageSettings,
}

impl PageSettings {
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: STORE_VERSION_BEFORE_CHECKERS,
            secrets: Vec::new(),
            grants: Vec::new(),
            checkers: Checkers::default(),
            log_key: None,
            page: PageSettings::default(),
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
