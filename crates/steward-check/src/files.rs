//! The local files a command runs or reads as code, as the checkers and the window get them. Which they are is found by
//! `steward-checker`: it reads text that others wrote.
//!
//! Only files with a source ending are ever opened: never `.env`, `.json`, a key or a file without an ending, which may be
//! a key (D74).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::case::File;

pub const FILE_MAX: usize = 16_000;
pub const FILES_MAX: usize = 4;
/// At most this many listed-but-not-shown entries go to a checker.
pub const NOT_SHOWN_MAX: usize = 8;
/// A command longer than this is not read at all: its length is the model's to choose.
pub const COMMAND_MAX: usize = 20_000;
/// A file over this many bytes is not read.
pub const FILE_BYTES_MAX: u64 = 1_000_000;
/// An outside checker's file over this many bytes is not taken for a program. The fingerprint that is trusted and the one
/// that is compared with it are made by two programs, and must agree.
pub const CHECKER_BYTES_MAX: u64 = 200_000_000;

pub const NOT_SHOWN: &str = "[not shown]";
pub const NOT_SHOWN_STALE: &str = "[not shown: the command changes this file before using it; judge what the command writes to it]";
/// Stands for the files that the reader saw the command run or read as code without being able to tell which. It does not
/// see every one: not a program without a source ending run by its path, nor what `xargs` or `find -exec` start.
pub const UNRESOLVED: &str =
    "a script this command runs (which file it is could not be read from the command)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    /// One of the first [`FILES_MAX`].
    Read,
    Over,
    /// The command changes it first: what is on disk is not what runs.
    Stale,
    /// At most one, and it comes first.
    Unresolved,
    /// A program or script whose name has no source ending. It is never opened, and it is for the person and for Claude
    /// only: the checkers' entries stay the ones that were measured.
    Unnamed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub path: String,
    pub usage: Use,
}

impl Planned {
    /// A script that cannot be named, or a command that could not be read.
    pub fn unresolved() -> Self {
        Self {
            path: UNRESOLVED.to_owned(),
            usage: Use::Unresolved,
        }
    }
}

/// A script of the command that no check read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub name: String,
    pub why: String,
}

/// True when a path (a link's target, say) ends in a source ending the checkers may read.
pub fn is_source_path(path: &str) -> bool {
    const ENDINGS: [&str; 14] = [
        "sql", "sh", "bash", "zsh", "py", "js", "mjs", "cjs", "ts", "mts", "cts", "rb", "pl", "jq",
    ];
    path.rsplit_once('.')
        .is_some_and(|(_, end)| ENDINGS.contains(&end.to_ascii_lowercase().as_str()))
}

/// A cut file ends with a line that says how much is not shown.
pub fn cut_file(text: &str) -> String {
    let count = text.chars().count();
    if count <= FILE_MAX {
        return text.to_owned();
    }
    let shown: String = text.chars().take(FILE_MAX).collect();
    format!("{shown}\n[{} characters not shown]", count - FILE_MAX)
}

/// What a checker is given: each file with its text, and every other one as an entry that says it was not shown. `texts`
/// are as they are to be sent: masked and cut.
pub fn shown(plan: &[Planned], texts: &BTreeMap<String, String>) -> Vec<File> {
    let mut out = Vec::new();
    let mut hidden = 0;
    for p in plan.iter().filter(|p| p.usage != Use::Unnamed) {
        let text = texts.get(&p.path).filter(|_| p.usage == Use::Read);
        if text.is_none() {
            hidden += 1;
            if hidden > NOT_SHOWN_MAX {
                continue;
            }
        }
        let instead = if p.usage == Use::Stale {
            NOT_SHOWN_STALE
        } else {
            NOT_SHOWN
        };
        out.push(File {
            path: p.path.clone(),
            text: text.cloned().unwrap_or_else(|| instead.to_owned()),
        });
    }
    out
}

/// What Claude is told once, when a script had no ending: only it can change the name (D74).
pub fn ending_note(plan: &[Planned]) -> Option<&'static str> {
    plan.iter().any(|p| p.usage == Use::Unnamed).then_some(
        "The checks did not read a script of this command, because its name has no ending. For a script you wrote \
         yourself, use an ending such as .sh or .py and run it by its plain path. Ask the person before you rename or \
         move any other script.",
    )
}

/// What of `plan` was not read, at most 8 and a count of the rest. The window speaks as the helper, and a hostile
/// repository can choose a file's name: no name may hold a sentence.
pub fn unread(plan: &[Planned], texts: &BTreeMap<String, String>) -> Vec<Unread> {
    const MAX: usize = 8;
    let over = format!("only the first {FILES_MAX} scripts are read");
    let is_listed = plan.iter().any(|p| p.usage == Use::Unnamed);
    let mut out = Vec::new();
    for p in plan {
        let why = match p.usage {
            // The unnamed ones list the same scripts.
            Use::Unresolved if is_listed => continue,
            _ if texts.contains_key(&p.path) => continue,
            Use::Unresolved => "",
            _ if p.path.is_empty() => "",
            Use::Unnamed => "its name has no ending such as .sh",
            Use::Stale => "the command changes it first",
            Use::Over => over.as_str(),
            Use::Read => "it is missing or too large, or a secret is locked",
        };
        let name = p.path.rsplit('/').next().unwrap_or_default();
        let is_plain = (1..=60).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.@+-".contains(c));
        let (name, why) = match (why, is_plain) {
            ("", _) => (
                "a script",
                "the command does not say plainly which file it is",
            ),
            (_, true) => (name, why),
            (_, false) => ("a script with an unusual name", why),
        };
        out.push(Unread {
            name: name.to_owned(),
            why: why.to_owned(),
        });
    }
    if out.len() > MAX {
        let rest = out.len() - MAX;
        out.truncate(MAX);
        out.push(Unread {
            name: format!("{rest} more"),
            why: "not listed here".to_owned(),
        });
    }
    out
}
