//! The one shape of every question (D80). A question says what a yes does; what that yes needs follows from it.
//!
//! To ask something new, write a function in [`crate::asks`]. Nothing else has to change: every place draws the parts
//! below, and the shared tests run on every question there.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Fail, Secret};

/// What a yes does. The only thing a question says about its own security.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// Nothing gets less protected.
    Harmless,
    /// It opens what is protected: a secret that needs a touch, or the log.
    Opens,
    /// A limit goes away or gets wider.
    Weakens,
    /// It cannot be undone.
    Final,
}

/// What a yes needs, from weakest to strongest. A no is always one click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    Click,
    /// A finger or the Mac password: a lock opens with it.
    Touch,
}

impl Effect {
    /// The only place that decides it.
    pub fn needs(self) -> Needs {
        match self {
            Self::Harmless => Needs::Click,
            Self::Opens | Self::Weakens | Self::Final => Needs::Touch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Run a command with a secret.
    Run,
    New,
    Change,
    /// Allow a secret in a folder.
    Allow,
    /// Something that is about no secret.
    Other,
}

/// One labelled line. `claude`: the words are Claude's, and are shown as such.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub label: String,
    pub text: String,
    #[serde(default)]
    pub claude: bool,
}

impl Fact {
    pub fn new(label: &str, text: impl Into<String>) -> Self {
        Self {
            label: label.to_owned(),
            text: text.into(),
            claude: false,
        }
    }
    #[must_use]
    pub fn by(mut self, who: crate::model::Who) -> Self {
        self.claude = who == crate::model::Who::Agent;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// Something a check found.
    Bad,
    /// Something a check could not tell.
    Unsure,
    Note,
}

/// What the checks have to say about a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub tone: Tone,
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default)]
    pub note: String,
}

impl Choice {
    pub fn new(
        value: impl Into<String>,
        label: impl Into<String>,
        note: impl Into<String>,
    ) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            note: note.into(),
        }
    }
}

/// Something the person fills in. A place that does not know one of these refuses the whole question: what it left out
/// could be what matters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "part", rename_all = "lowercase", deny_unknown_fields)]
pub enum Part {
    /// One of several.
    Pick {
        id: String,
        label: String,
        choices: Vec<Choice>,
        chosen: String,
    },
    /// Any of several, all ticked at first.
    Ticks {
        id: String,
        label: String,
        choices: Vec<Choice>,
        #[serde(default)]
        claude: bool,
    },
    /// Words for Claude. They go with a no.
    Words { label: String },
    /// A secret's value, with hidden typing.
    Value { label: String },
}

/// A question as the core writes it. Everything a place needs to draw it, and nothing it has to decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub kind: Kind,
    pub effect: Effect,
    /// The whole question in one line.
    pub title: String,
    /// The secret it is about. Empty when there is none.
    pub secret: String,
    /// The level of that secret, in words.
    pub level: String,
    /// Who asks, when it has to be said: a program outside Claude, or which session a yes is good for.
    pub asked_by: String,
    pub facts: Vec<Fact>,
    pub findings: Vec<Finding>,
    /// The whole command, verbatim.
    pub command: Option<String>,
    pub parts: Vec<Part>,
    /// What the answer is good for.
    pub note: String,
    /// A yes keeps the secret open for the session.
    pub lasts: bool,
    pub no: String,
    pub yes: String,
}

impl Question {
    pub fn needs(&self) -> Needs {
        self.effect.needs()
    }
}

/// What the person filled in.
#[derive(Debug, Default)]
pub struct Filled {
    pub picks: BTreeMap<String, String>,
    pub ticks: BTreeMap<String, Vec<String>>,
    pub value: Option<Secret>,
}

impl Filled {
    /// The choice for `id`. It is one that was offered: [`Question::check_filled`] looked.
    pub fn pick(&self, id: &str) -> Result<&str, Fail> {
        self.picks
            .get(id)
            .map(String::as_str)
            .ok_or_else(|| Fail::internal("The answer leaves a choice open."))
    }
}

impl Question {
    /// Whether an answer fills in exactly what was asked: a place could be wrong, or hostile.
    pub(crate) fn check_filled(&self, filled: &Filled) -> Result<(), Fail> {
        let wrong = || Fail::internal("The answer does not fit the question.");
        let offers = |choices: &[Choice], value: &str| choices.iter().any(|c| c.value == value);
        let (mut picks, mut ticks, mut values) = (0, 0, 0);
        for part in &self.parts {
            match part {
                Part::Pick { id, choices, .. } => {
                    let chosen = filled.picks.get(id).ok_or_else(wrong)?;
                    if !offers(choices, chosen) {
                        return Err(wrong());
                    }
                    picks += 1;
                }
                Part::Ticks { id, choices, .. } => {
                    let on = filled.ticks.get(id).ok_or_else(wrong)?;
                    if !on.iter().all(|v| offers(choices, v)) {
                        return Err(wrong());
                    }
                    ticks += 1;
                }
                Part::Value { .. } => {
                    if filled.value.is_none() {
                        return Err(wrong());
                    }
                    values += 1;
                }
                Part::Words { .. } => {}
            }
        }
        let has_more = filled.picks.len() != picks
            || filled.ticks.len() != ticks
            || usize::from(filled.value.is_some()) != values;
        if has_more { Err(wrong()) } else { Ok(()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_harmless_yes_is_a_click() {
        assert_eq!(Effect::Harmless.needs(), Needs::Click);
        for e in [Effect::Opens, Effect::Weakens, Effect::Final] {
            assert_eq!(e.needs(), Needs::Touch);
        }
    }

    fn asked() -> Question {
        Question {
            kind: Kind::New,
            effect: Effect::Harmless,
            title: "Add it?".into(),
            secret: String::new(),
            level: String::new(),
            asked_by: String::new(),
            facts: vec![],
            findings: vec![],
            command: None,
            parts: vec![
                Part::Pick {
                    id: "level".into(),
                    label: String::new(),
                    choices: vec![Choice::new("open", "", ""), Choice::new("always", "", "")],
                    chosen: "open".into(),
                },
                Part::Ticks {
                    id: "rules".into(),
                    label: String::new(),
                    choices: vec![Choice::new("1", "", "")],
                    claude: false,
                },
                Part::Value {
                    label: String::new(),
                },
            ],
            note: String::new(),
            lasts: false,
            no: String::new(),
            yes: String::new(),
        }
    }

    fn filled() -> Filled {
        Filled {
            picks: BTreeMap::from([("level".into(), "always".into())]),
            ticks: BTreeMap::from([("rules".into(), vec![])]),
            value: Some(Secret::new(b"x".to_vec())),
        }
    }

    #[test]
    fn an_answer_fills_in_exactly_what_was_asked() {
        assert!(asked().check_filled(&filled()).is_ok());
        let spoil: [fn(&mut Filled); 7] = [
            |f| f.picks.clear(),
            |f| drop(f.picks.insert("level".into(), "none".into())),
            |f| drop(f.picks.insert("more".into(), "open".into())),
            |f| f.ticks.clear(),
            |f| drop(f.ticks.insert("rules".into(), vec!["2".into()])),
            |f| drop(f.ticks.insert("more".into(), vec![])),
            |f| f.value = None,
        ];
        for (i, spoil) in spoil.into_iter().enumerate() {
            let mut f = filled();
            spoil(&mut f);
            assert!(asked().check_filled(&f).is_err(), "case {i}");
        }
        let mut plain = asked();
        plain.parts.pop();
        assert!(
            plain.check_filled(&filled()).is_err(),
            "a value nobody asked for"
        );
    }

    #[test]
    fn a_part_that_is_not_known_makes_the_question_unreadable() {
        let text = serde_json::to_string(&asked()).unwrap();
        assert!(serde_json::from_str::<Question>(&text).is_ok());
        let newer = text.replace("\"part\":\"value\"", "\"part\":\"drawing\"");
        assert!(serde_json::from_str::<Question>(&newer).is_err());
        let more = text.replacen('{', "{\"danger\":\"x\",", 1);
        assert!(serde_json::from_str::<Question>(&more).is_err());
    }
}
