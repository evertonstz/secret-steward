//! What the helper gives `steward-checker`, and what comes back. One job asks one checker one thing.

use serde::{Deserialize, Serialize};

use crate::case::{Answer, Case, Topic};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Checker {
    Jev {
        key: String,
    },
    Claude {
        model: String,
    },
    /// A program of the person's own.
    Program {
        path: String,
    },
}

/// The key is on its way to the checking program, and to nothing that prints.
impl std::fmt::Debug for Checker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Jev { .. } => f.write_str("Jev"),
            Self::Claude { model } => write!(f, "Claude({model})"),
            Self::Program { path } => write!(f, "Program({path})"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub checker: Checker,
    pub topic: Topic,
    pub case: Case,
    /// The person's home folder, where their Claude Code and its login are.
    pub home: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub answer: Result<Answer, String>,
    /// The fingerprint of an outside checker's file, as it was before and after it ran. Trust holds for one (D88).
    pub sha256: Option<String>,
}

/// Which scripts does this command run? The reply is a list of [`crate::files::Planned`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Read {
    pub command: String,
    pub folder: String,
    pub home: String,
}

/// What `steward-checker` gets: one of these, once.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Request {
    Ask(Box<Job>),
    Plan(Read),
}
