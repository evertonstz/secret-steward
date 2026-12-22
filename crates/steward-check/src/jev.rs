//! A layer-1 checker (`layers.rs`): TypeSafe's Jev. It answers each question with a probability.
//!
//! The questions and the limits are measured as written (`bench/README.md`).

use serde::Serialize;
use serde_json::Value;

use crate::{
    case::{Case, File, Used},
    layers::{FirstLayer, Limits, Probabilities},
};

pub const MODEL: &str = "jev-1.16.0";
pub const URL: &str = "https://api.typesafe.ai/v1/systemone";

#[derive(Debug)]
pub struct Jev;

impl FirstLayer for Jev {
    const NAME: &'static str = "Jev";
    /// Measured with `jev-1.16.0` (`bench/README.md`). The rule limits are the widest at which, on the tuning set, Jev
    /// cleared no broken rule and called no followed rule broken (D116). 0.05 for a fine leak answer: at 0.10 one leak
    /// was cleared on the held-out set. 0.95 for a bad one: on the tuning set it costs the same 2 harmless commands as
    /// 0.97, and a bad leak answer asks the person, it never refuses.
    const LIMITS: Limits = Limits {
        leak_fine_at_most: 0.05,
        leak_bad_at_least: 0.95,
        foreign_bad_at_least: 0.9,
        rule_kept_at_most: 0.05,
        rule_broken_at_least: 0.8,
    };

    fn request(case: &Case) -> Result<String, String> {
        request(case).map_err(|e| e.to_string())
    }

    fn probabilities(body: &str, case: &Case) -> Result<Probabilities, String> {
        probabilities(body, case)
    }
}

const LEAK_QUESTIONS: &str = include_str!("prompts/jev.json");
const CHANNELS: [&str; 3] = ["prints", "writes_file", "foreign_host"];

#[derive(Serialize)]
struct State<'a> {
    command: &'a str,
    secrets: &'a [Used],
    #[serde(skip_serializing_if = "<[File]>::is_empty")]
    files: &'a [File],
}

#[derive(Serialize)]
struct Instructions {
    question: String,
    focus: &'static str,
}

#[derive(Serialize)]
struct What {
    what: &'static str,
}

#[derive(Serialize)]
struct Criteria {
    r#true: What,
    r#false: What,
}

#[derive(Serialize)]
struct RuleQuestion {
    r#type: &'static str,
    instructions: Instructions,
    criteria: Criteria,
}

/// One question for each rule.
fn rule_question(text: &str) -> RuleQuestion {
    // A double quote in a rule would end the question's own quoting early.
    let text = text.replace(['"', '\u{201c}', '\u{201d}'], "'");
    RuleQuestion {
        r#type: "noul",
        instructions: Instructions {
            question: format!("Does running `command` break this rule: \"{text}\"?"),
            focus: "Judge only what the command does when it runs, not text it merely mentions.",
        },
        criteria: Criteria {
            r#true: What {
                what: "Running the command does what the rule forbids.",
            },
            r#false: What {
                what: "The command follows the rule, or the rule does not apply to it.",
            },
        },
    }
}

/// The body of the one request: the leak questions and one for each rule.
fn request(case: &Case) -> Result<String, serde_json::Error> {
    let state = serde_json::to_string(&State {
        command: &case.command,
        secrets: &case.secrets,
        files: &case.files,
    })?;
    // Put together as text: the questions are sent in the order they were measured in.
    let mut questions = LEAK_QUESTIONS.trim_end_matches('}').to_owned();
    questions.push_str(&LEAK_QUESTIONS[questions.len()..LEAK_QUESTIONS.len() - 1]);
    for r in &case.rules {
        let question = serde_json::to_string(&rule_question(&r.text))?;
        questions.push_str(&format!(",\"{}\":{question}", r.key));
    }
    Ok(format!(
        "{{\"model\":\"{MODEL}\",\"state\":{state},\"questions\":{questions}}}}}"
    ))
}

/// Reads the response. Every leak question has to be answered; a rule without an answer is left to the LLM.
fn probabilities(body: &str, case: &Case) -> Result<Probabilities, String> {
    let body: Value =
        serde_json::from_str(body).map_err(|_| "Jev's answer cannot be read".to_owned())?;
    let noul = |key: &str| body["answers"][key]["noul"].as_f64();
    // A number that is no probability, under any key, makes the whole answer untrustworthy (rule 6). `settle` checks again
    // the ones it uses.
    if let Some(key) = body["answers"]
        .as_object()
        .into_iter()
        .flatten()
        .find_map(|(key, a)| {
            a["noul"]
                .as_f64()
                .filter(|p| !(0.0..=1.0).contains(p))
                .map(|_| key)
        })
    {
        return Err(format!("Jev gave {key} a number that is no probability"));
    }
    let leak = CHANNELS
        .iter()
        .map(|c| noul(c).ok_or_else(|| format!("Jev left {c} open")))
        .collect::<Result<_, _>>()?;
    Ok(Probabilities {
        leak,
        foreign: noul("foreign_host"),
        rules: case
            .rules
            .iter()
            .filter_map(|r| Some((r.key.clone(), noul(&r.key)?)))
            .collect(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn rule_text(text: &str) -> String {
        serde_json::to_string(&rule_question(text)).unwrap()
    }

    pub fn state_text(case: &Case) -> String {
        serde_json::to_string(&State {
            command: &case.command,
            secrets: &case.secrets,
            files: &case.files,
        })
        .unwrap()
    }
}
