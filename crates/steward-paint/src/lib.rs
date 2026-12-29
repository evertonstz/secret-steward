//! Colours for a command (D70), the same for every place that shows one: the Mac window and the page get the same spans
//! and only choose the colour of each kind. They help to read it and decide nothing: where anything goes wrong there are none, and the
//! command is shown as it is.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::OnceLock,
    time::{Duration, Instant},
};

use serde::Serialize;
use syntect::parsing::{ParseState, ScopeStack, ScopeStackOp, SyntaxSet};

/// A longer command has no colours: the highlighter's time grows faster than the text.
const LONGEST: usize = 20_000;
/// So many places with the secret's name stand out; every piece costs the window time.
const NAMES_MAX: usize = 200;
/// The person waits for the window, not for its colours.
const PATIENCE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Program,
    Flag,
    Text,
    Variable,
    Operator,
    Comment,
    Secret,
}

/// Where it starts and how long it is, in the UTF-16 units that AppKit counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Span(pub usize, pub usize, pub Kind);

fn kind_of(stack: &ScopeStack) -> Option<Kind> {
    let mut kind = None;
    for scope in stack.as_slice() {
        let name = scope.build_string();
        let is = |starts: &[&str]| starts.iter().any(|s| name.starts_with(s));
        if is(&["comment"]) {
            kind = Some(Kind::Comment);
        } else if is(&["string"]) && !is(&["string.unquoted.shell"]) {
            kind = Some(Kind::Text);
        } else if is(&["variable.function", "support.function", "keyword.control"]) {
            kind = Some(Kind::Program);
        } else if is(&[
            "variable.parameter.option",
            "punctuation.definition.parameter",
        ]) {
            kind = Some(Kind::Flag);
        } else if is(&[
            "variable.other",
            "punctuation.definition.variable",
            "meta.group.expansion",
        ]) {
            kind = Some(Kind::Variable);
        } else if is(&["keyword.operator"]) {
            kind = Some(Kind::Operator);
        }
    }
    kind
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn shell(command: &str) -> Option<Vec<Span>> {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    let began = Instant::now();
    let set = SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines);
    let mut state = ParseState::new(set.find_syntax_by_extension("sh")?);
    let (mut stack, mut spans, mut at) = (ScopeStack::new(), Vec::new(), 0);
    for line in command.split_inclusive('\n') {
        if began.elapsed() > PATIENCE {
            return None;
        }
        let changes = state.parse_line(line, set).ok()?;
        let mut from = 0;
        for (to, change) in changes
            .iter()
            .chain(std::iter::once(&(line.len(), ScopeStackOp::Noop)))
        {
            let piece = line.get(from..*to)?;
            let count = units(piece);
            if let Some(kind) = kind_of(&stack).filter(|_| !piece.trim().is_empty()) {
                spans.push(Span(at, count, kind));
            }
            at += count;
            from = *to;
            stack.apply(change).ok()?;
        }
    }
    Some(spans)
}

/// The places that name the secret, last in the list: they are drawn over what the highlighter says.
fn names(command: &str, secret: &str) -> Vec<Span> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut seen, mut count) = (0, 0);
    command
        .match_indices(secret)
        .filter(|(at, _)| {
            !command[..*at].ends_with(is_word) && !command[at + secret.len()..].starts_with(is_word)
        })
        .take(NAMES_MAX)
        .map(|(at, _)| {
            count += units(&command[seen..at]);
            seen = at;
            let dollar = usize::from(command[..at].ends_with('$'));
            Span(count - dollar, units(secret) + dollar, Kind::Secret)
        })
        .collect()
}

pub fn paint(command: &str, secret: &str) -> Vec<Span> {
    let mut spans = if command.len() > LONGEST {
        Vec::new()
    } else {
        // The text can be hostile. A failure in the highlighter must not become a window that does not open.
        catch_unwind(AssertUnwindSafe(|| shell(command)))
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    if !secret.is_empty() {
        spans.extend(names(command, secret));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "DB_URL_a1b2c3";

    /// The painted pieces as text, with their kinds.
    fn pieces(command: &str) -> Vec<(String, Kind)> {
        let units: Vec<u16> = command.encode_utf16().collect();
        paint(command, SECRET)
            .into_iter()
            .map(|Span(at, count, kind)| {
                let text = String::from_utf16(&units[at..at + count]).unwrap();
                (text.trim().to_owned(), kind)
            })
            .collect()
    }

    #[test]
    fn the_parts_of_a_command_are_told_apart() {
        let found =
            pieces("cd x && psql \"$DB_URL_a1b2c3\" -c 'select 1' | tee \"$HOME/é😀.txt\" # done");
        for (text, kind) in [
            ("cd", Kind::Program),
            ("&&", Kind::Operator),
            ("psql", Kind::Program),
            ("$DB_URL_a1b2c3", Kind::Secret),
            ("select 1", Kind::Text),
            ("|", Kind::Operator),
            ("tee", Kind::Program),
            ("HOME", Kind::Variable),
            ("/é😀.txt", Kind::Text),
            ("done", Kind::Comment),
        ] {
            assert!(
                found.contains(&(text.to_owned(), kind)),
                "{text}: {found:?}"
            );
        }
    }

    #[test]
    fn only_the_whole_name_is_the_secret() {
        let count = |c: &str| {
            let spans = paint(c, SECRET);
            spans.iter().filter(|s| s.2 == Kind::Secret).count()
        };
        assert_eq!(
            count("echo $DB_URL_a1b2c3 ${DB_URL_a1b2c3} DB_URL_a1b2c3"),
            3
        );
        assert_eq!(count("echo $DB_URL_a1b2c3x $MY_DB_URL_a1b2c3"), 0);
    }

    #[test]
    fn odd_and_huge_commands_are_quick_and_stay_inside_the_text() {
        let began = Instant::now();
        for command in [
            String::new(),
            "echo \"never closed; $(".into(),
            "\"$(".repeat(6_000),
            "${".repeat(10_000),
            "a".repeat(LONGEST),
            "<<A\n".repeat(5_000),
            format!("echo {} $DB_URL_a1b2c3", "x".repeat(LONGEST)),
        ] {
            let end = units(&command);
            for Span(at, count, _) in paint(&command, SECRET) {
                assert!(count > 0 && at + count <= end);
            }
        }
        assert!(began.elapsed() < Duration::from_secs(10));
        // Too long for colours, and the secret still stands out.
        let long = format!("{} $DB_URL_a1b2c3", "x ".repeat(LONGEST));
        assert_eq!(paint(&long, SECRET).len(), 1);
        let many = "é $DB_URL_a1b2c3 ".repeat(60_000);
        let spans = paint(&many, SECRET);
        assert_eq!(spans.len(), NAMES_MAX);
        // Counted in UTF-16 units: 17 from one to the next.
        assert!(spans.iter().enumerate().all(|(i, s)| s.0 == 2 + 17 * i));
    }
}
