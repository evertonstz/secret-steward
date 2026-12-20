use serde::{Deserialize, Serialize};

/// Why nothing happened. The names are part of the protocol (`docs/protocol.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Declined,
    Timeout,
    Unavailable,
    Unsigned,
    UnknownSecret,
    NotUsable,
    NotAllowed,
    ProgramRefused,
    Refused,
    Invalid,
    Internal,
}

/// A "no". The message is one plain sentence for the person and the model; it never holds a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("{message}")]
pub struct Fail {
    #[serde(rename = "error")]
    pub code: Code,
    pub message: String,
}

impl Fail {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::Invalid, message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Code::Internal, message)
    }
    pub fn unknown(name: &str) -> Self {
        Self::new(
            Code::UnknownSecret,
            format!("There is no secret named {name}."),
        )
    }
}
