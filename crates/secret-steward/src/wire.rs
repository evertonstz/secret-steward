//! The JSON of `docs/protocol.md`, and the few messages the program sends itself.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use steward_core::{
    Fail,
    model::{GrantKind, Level, RuleKind, Who, Workspace},
};

pub const PROTOCOL: u32 = 1;
const LINE_MAX: u64 = 16 * 1024 * 1024;

const fn five_minutes() -> u32 {
    300
}

#[derive(Debug, Serialize, Deserialize)]
pub struct NewRule {
    pub kind: RuleKind,
    pub text: String,
}

/// One connection between the command and the agent.
#[derive(Debug)]
pub struct Line {
    from: BufReader<UnixStream>,
    out: UnixStream,
}

impl Line {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        let out = stream.try_clone()?;
        Ok(Self {
            from: BufReader::new(stream),
            out,
        })
    }
    pub fn send(&mut self, message: &impl Serialize) -> io::Result<()> {
        send(&mut self.out, message)
    }
    pub fn receive<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        receive(&mut self.from)
    }
}

/// What the plugin may ask for, through `secret-steward call`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Call {
    Status,
    List,
    Add {
        name: String,
        base: String,
        description: String,
        home: String,
        by: Who,
        level: Level,
        #[serde(default)]
        programs: Vec<String>,
        #[serde(default)]
        rules: Vec<NewRule>,
        #[serde(default = "five_minutes")]
        timeout_sec: u32,
    },
    SetValue {
        name: String,
        by: Who,
        #[serde(default = "five_minutes")]
        timeout_sec: u32,
    },
    Edit {
        name: String,
        by: Who,
        description: Option<String>,
        level: Option<Level>,
        programs: Option<Vec<String>>,
    },
    RuleAdd {
        name: String,
        by: Who,
        kind: RuleKind,
        text: String,
    },
    RuleKind {
        name: String,
        by: Who,
        id: u32,
        kind: RuleKind,
    },
    RuleRemove {
        name: String,
        by: Who,
        id: u32,
    },
    Grant {
        name: String,
        by: Who,
        key: String,
        kind: GrantKind,
    },
    Revoke {
        name: String,
        workspace: Workspace,
    },
    Remove {
        name: String,
    },
    Warn {
        ticket: String,
        #[serde(default)]
        warnings: Vec<String>,
    },
    Mask {
        names: Vec<String>,
        text: String,
    },
    LockAdd {
        name: String,
        lock: String,
    },
    LockRemove {
        name: String,
        lock: String,
    },
}

/// A command to run, from `secret-steward run`.
#[derive(Debug, Serialize, Deserialize)]
pub struct RunMessage {
    pub ticket: String,
    pub names: Vec<String>,
    pub command: String,
    pub workspace: Workspace,
    pub folder: String,
    pub shell: String,
    /// The caller's PATH, to find a listed program.
    pub path: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Body {
    /// `rex`: the caller can open a Rex terminal for typing a value.
    Call {
        call: Call,
        rex: bool,
    },
    Run(RunMessage),
    /// From `secret-steward type`: a terminal is ready for the value of this ticket.
    Typing(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Message {
    pub version: String,
    pub body: Body,
}

/// What may run, with the values. Only ever sent to this same signed program.
#[derive(Serialize, Deserialize)]
pub struct Allowed {
    pub command: String,
    /// Set when the command must run as a plain call, without a shell.
    pub program: Option<String>,
    /// Name and base64 value. The text is wiped when it is dropped, like the value it encodes.
    pub values: Vec<(String, zeroize::Zeroizing<String>)>,
}

impl std::fmt::Debug for Allowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Allowed")
    }
}

pub fn yes(mut fields: Value) -> Value {
    if let Some(o) = fields.as_object_mut() {
        o.insert("ok".into(), true.into());
    }
    fields
}

pub fn no(fail: &Fail) -> Value {
    let mut v = serde_json::to_value(fail).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.insert("ok".into(), false.into());
    }
    v
}

fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = zeroize::Zeroizing::new(serde_json::to_vec(message)?);
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// One line. An end without a line is an error: the other side went away.
fn receive<T: DeserializeOwned>(from: &mut BufReader<impl Read>) -> io::Result<T> {
    let mut line = zeroize::Zeroizing::new(Vec::new());
    from.by_ref().take(LINE_MAX).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&line)?)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use zeroize::{ZeroizeOnDrop, Zeroizing};

    fn wiped<T: ZeroizeOnDrop>(_: &T) {}

    #[test]
    fn the_values_that_cross_the_socket_are_wiped_when_dropped() {
        let allowed = Allowed {
            command: "x".into(),
            program: None,
            values: vec![("K_a1b2c3".into(), Zeroizing::new("dmFsdWU=".into()))],
        };
        wiped(&allowed.values[0].1);
        let line = serde_json::to_string(&allowed).unwrap();
        let back: Allowed = serde_json::from_str(&line).unwrap();
        assert_eq!(back.values[0].1.as_str(), "dmFsdWU=");
        wiped(&back.values[0].1);
    }
}
