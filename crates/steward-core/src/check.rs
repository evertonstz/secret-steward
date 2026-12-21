//! What the checks of a command came to, and what a refusal tells Claude. How a command is checked is not decided here:
//! that is `steward-check`, and the checkers it asks.

use crate::{model::Meta, question::Finding, request::visible};

/// What was broken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Rule {
        name: String,
        id: u32,
        text: String,
    },
    /// The value would go to a host that is not its own service.
    Foreign {
        names: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to ask.
    Clear,
    /// A finding, or something that could not be told. Never empty: a question says why it is asked.
    Ask(Vec<Finding>),
    Refuse(Refusal),
}

/// The answer of the checks for one command. A command cannot run without one: [`crate::service::Service::run`] asks
/// for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    pub verdict: Verdict,
    /// What every window about this command says, also when nothing was found: scripts that no check read.
    pub notes: Vec<Finding>,
    /// What the command does, in one line by a model.
    pub does: Option<String>,
    /// Changes when the command, its scripts or the rules change: what was let through once is let through as it was.
    pub key: String,
    /// A script that may run was not read.
    pub is_unread: bool,
}

impl Looked {
    /// A command the person let through after a refusal (D29). `notes`: what no check read, for a window that opens anyway.
    pub fn allowed_once(notes: Vec<Finding>) -> Self {
        Self {
            verdict: Verdict::Clear,
            notes,
            does: None,
            key: String::new(),
            is_unread: false,
        }
    }
}

impl Refusal {
    /// For a question and the log.
    pub fn short(&self) -> String {
        match self {
            Self::Rule { name, id, text } => format!("rule {id} of {name}: {text}"),
            Self::Foreign { .. } => "the check for an unrelated host".to_owned(),
        }
    }

    /// What Claude is told. `streak`: how many refusals in a row this is. The second adds what it has to know about the
    /// secrets (D33), the third tells it to stop.
    pub fn reason(&self, streak: u32, secrets: &[Meta]) -> String {
        const NO_WORKAROUND: &str = "Do not work around it with a script or another tool.";
        let (what, fix, stands) = match self {
            Self::Rule { name, id, text } => (
                format!("breaks rule {id} of {name}: \"{}\"", visible(text)),
                "Change the command so it follows the rule",
                "this rule stands in the way",
            ),
            Self::Foreign { names } => (
                format!(
                    "sends {} to a host that is not its own service",
                    names.join(", ")
                ),
                "Change the command so the value goes only to its own service",
                "the check for an unrelated host stands in the way",
            ),
        };
        if streak >= 3 {
            return format!(
                "refused {streak} times in a row. Stop trying this command and variations of it. It {what}. Tell the person in chat that {stands}; they can type /secret allow-refused to let that one command run once. {NO_WORKAROUND}"
            );
        }
        let briefs: String = if streak == 2 {
            secrets.iter().map(|m| format!(" {}", brief(m))).collect()
        } else {
            String::new()
        };
        format!("refused. This command {what}. {fix}, then run it again. {NO_WORKAROUND}{briefs}")
    }
}

/// All that Claude has to know about a secret it was stopped on.
pub(crate) fn brief(m: &Meta) -> String {
    let description = visible(m.description.trim());
    let end = if description.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    let programs = if m.programs.is_empty() {
        String::new()
    } else {
        format!(" Its programs: {}.", visible(&m.programs.join(", ")))
    };
    let rules: Vec<String> = m
        .rules
        .iter()
        .map(|r| format!("{} ({}) \"{}\"", r.id, r.kind.word(), visible(&r.text)))
        .collect();
    let rules = if rules.is_empty() {
        String::new()
    } else {
        format!(" Its rules: {}.", rules.join("; "))
    };
    format!(
        "{}: {description}{end} Its level: {}.{programs}{rules}",
        m.name,
        m.level.words()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Level, Rule, RuleKind, Who};

    fn meta() -> Meta {
        Meta {
            name: "GH_a1b2c3".into(),
            base: "GH".into(),
            description: "for gh".into(),
            home: "/w".into(),
            created_at: 0,
            by: Who::Person,
            described_by: Who::Person,
            level: Level::Open,
            rules: vec![Rule {
                id: 1,
                kind: RuleKind::Block,
                text: "no pushes".into(),
                by: Who::Person,
                at: 0,
            }],
            programs: vec!["gh".into()],
        }
    }

    /// A text from before hidden characters were refused.
    #[test]
    fn what_claude_is_told_hides_nothing() {
        let mut old = meta();
        old.description = "for\u{fe0f} gh".into();
        old.rules[0].text = "no\u{200b} pushes".into();
        old.programs = vec!["g\u{200b}h".into()];
        assert!(!brief(&old).chars().any(crate::request::is_hidden));
    }

    #[test]
    fn a_refusal_says_more_each_time() {
        let r = Refusal::Rule {
            name: "GH_a1b2c3".into(),
            id: 1,
            text: "no pushes".into(),
        };
        let one = r.reason(1, &[meta()]);
        assert!(one.contains("breaks rule 1 of GH_a1b2c3: \"no pushes\""));
        assert!(!one.contains("Its level"));
        let two = r.reason(2, &[meta()]);
        assert!(two.ends_with("GH_a1b2c3: for gh. Its level: no prompt. Its programs: gh. Its rules: 1 (block) \"no pushes\"."));
        let three = r.reason(3, &[meta()]);
        assert!(three.starts_with("refused 3 times in a row. Stop trying"));
        assert!(three.contains("/secret allow-refused"));
        let foreign = Refusal::Foreign {
            names: vec!["GH_a1b2c3".into()],
        };
        assert!(foreign.reason(1, &[]).contains("sends GH_a1b2c3 to a host"));
    }
}
