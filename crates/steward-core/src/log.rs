//! The last commands that used a secret. Never a value.

use serde::{Deserialize, Serialize};

pub const ENTRIES_MAX: usize = 200;
const COMMAND_MAX: usize = 2000;
/// Stands for a command that could hold the value of a locked secret.
pub const NOT_KEPT: &str = "[command not kept: a secret was locked, so a value typed into the command could not be hidden]";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub at: u64,
    pub asked_by: String,
    pub folder: String,
    pub names: Vec<String>,
    pub command: String,
    pub outcome: Outcome,
    /// What was found, or why it was refused.
    pub why: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Nobody was asked.
    Ran,
    /// The person said yes.
    Approved,
    /// A rule or the check for an unrelated host stopped it.
    Refused,
    /// The person said no or did not answer, or it could not run.
    Stopped,
    /// A refused command the person let through once.
    #[serde(rename = "allowed_once")]
    AllowedOnce,
}

impl Outcome {
    pub fn words(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Approved => "ran after your yes",
            Self::Refused => "refused",
            Self::Stopped => "did not run",
            Self::AllowedOnce => "ran once, because you allowed it",
        }
    }
}

/// A command may hold a whole script.
pub fn cut(command: &str) -> String {
    let count = command.chars().count();
    if count <= COMMAND_MAX {
        return command.to_owned();
    }
    let start: String = command.chars().take(COMMAND_MAX).collect();
    format!("{start}… [{} more characters]", count - COMMAND_MAX)
}
