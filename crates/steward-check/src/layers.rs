//! The two kinds of checker, and the order they are asked in (D117). Every provider implements the contract of its kind;
//! the order, and what an answer comes to, are written here once, and no provider changes them.
//!
//! 1. A **layer-1 checker** ([`FirstLayer`]) is fast, cheap and gives probabilities (Jev today). It is asked first, once,
//!    about everything. It answers each question with a probability and brings its own measured [`Limits`]. What it is sure
//!    of is settled at once, kept or broken, refusals included ([`settle`]). A question it leaves out counts as not sure;
//!    a failure or a number that is no probability is no answer at all, and the LLM checks everything. Never as fine.
//! 2. An **LLM checker** ([`Llm`]) is the fallback (Claude Haiku today). It is always on: without a layer-1 checker, or when
//!    that one fails, it is asked about everything. Otherwise it is asked only what layer 1 is not sure of ([`fallback`]),
//!    and decides that alone. When layer 1 was asked and failed, a break only the LLM sees asks the person
//!    (`decide.rs`).
//!
//! One provider of each kind is asked. An outside checker of the person's own is neither kind: it runs beside them, can
//! stop a command and, when trusted, clear one (D79).

use std::collections::BTreeMap;

use crate::case::{Answer, Case, CaseRule, Says, Topic};

/// The probability of each answer of a layer-1 checker.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probabilities {
    /// One for each way the value may leak. The highest counts. None at all is no answer.
    pub leak: Vec<f64>,
    /// That the value goes to a host that is not its own service.
    pub foreign: Option<f64>,
    /// By the rule's key, that the rule is broken. A rule left out is not sure.
    pub rules: BTreeMap<String, f64>,
}

/// Where a layer-1 checker is sure. Measured for each provider and model on `bench/`, and written down there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// At or below it the command leaks nothing, and the LLM is not asked about the leak.
    pub leak_fine_at_most: f64,
    /// At or above it, it leaks.
    pub leak_bad_at_least: f64,
    /// At or above it the value goes to an unrelated host; with an address in the command that refuses.
    pub foreign_bad_at_least: f64,
    /// At or below it a rule is kept, and the LLM is not asked about it.
    pub rule_kept_at_most: f64,
    /// At or above it a rule is broken, and the LLM is not asked about it: a block rule refuses.
    pub rule_broken_at_least: f64,
}

/// The contract of a layer-1 checker. The transport (an HTTPS call, a program) is the checking program's; what is asked
/// and how the answer is read are the provider's; what the answer comes to is [`settle`]'s.
pub trait FirstLayer {
    /// As a person sees it in a window.
    const NAME: &'static str;
    const LIMITS: Limits;
    /// One request with every question: the leak, the host and each rule of the case.
    fn request(case: &Case) -> Result<String, String>;
    /// Every leak question has to be answered; a rule may be left out.
    fn probabilities(body: &str, case: &Case) -> Result<Probabilities, String>;
}

/// The contract of an LLM checker: one topic at a time, answered in words.
pub trait Llm {
    /// As a person sees it in a window.
    const NAME: &'static str;
    fn system(topic: Topic) -> &'static str;
    /// The message about the case. Text that others wrote has its tags neutralised.
    fn prompt(topic: Topic, case: &Case) -> String;
    /// An answer that is not whole is an error, never a "fine".
    fn read(topic: Topic, text: &str, case: &Case) -> Result<Answer, String>;
}

/// What a layer-1 answer comes to, for every provider alike.
pub fn settle<L: FirstLayer>(body: &str, case: &Case) -> Result<Answer, String> {
    let p = L::probabilities(body, case)?;
    // A number that is no probability is an error: read as one, it could clear a question alone (rule 6).
    let all = p.leak.iter().chain(&p.foreign).chain(p.rules.values());
    if all.clone().any(|p| !(0.0..=1.0).contains(p)) {
        return Err(format!("{} gave a number that is no probability", L::NAME));
    }
    let leak = p
        .leak
        .iter()
        .copied()
        .reduce(f64::max)
        .ok_or_else(|| format!("{} left the leak open", L::NAME))?;
    let l = L::LIMITS;
    let sure = |p: f64, fine_at_most: f64, bad_at_least: f64| {
        if p <= fine_at_most {
            Says::Fine
        } else if p >= bad_at_least {
            Says::Bad
        } else {
            Says::Unsure
        }
    };
    let rules = case
        .rules
        .iter()
        .filter_map(|r| {
            let p = *p.rules.get(&r.key)?;
            Some((
                r.key.clone(),
                sure(p, l.rule_kept_at_most, l.rule_broken_at_least),
            ))
        })
        .collect();
    Ok(Answer {
        leak: Some(sure(leak, l.leak_fine_at_most, l.leak_bad_at_least)),
        foreign: p.foreign.map(|p| {
            if p >= l.foreign_bad_at_least {
                Says::Bad
            } else {
                Says::Fine
            }
        }),
        rules,
        ..Answer::default()
    })
}

/// What the LLM is asked after layer 1 answered, or did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallback {
    pub leak: bool,
    /// The case with only these rules goes to the LLM. Empty: it is not asked about rules.
    pub rules: Vec<CaseRule>,
}

/// The LLM gets what layer 1 is not sure of, and everything without an answer of layer 1 (D8, D17, D115, D117).
pub fn fallback(case: &Case, first: Option<&Answer>) -> Fallback {
    let is_sure = |says: Option<&Says>| matches!(says, Some(Says::Fine | Says::Bad));
    Fallback {
        leak: !is_sure(first.and_then(|a| a.leak.as_ref())),
        rules: case
            .rules
            .iter()
            .filter(|r| !is_sure(first.and_then(|a| a.rules.get(&r.key))))
            .cloned()
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use steward_core::model::RuleKind;

    use super::*;
    use crate::case::{Used, VERSION};

    fn case() -> Case {
        Case {
            v: VERSION,
            command: "curl https://h".into(),
            secrets: vec![Used {
                name: "K_a1b2c3".into(),
                service: "s".into(),
            }],
            rules: (1..=2)
                .map(|id| CaseRule {
                    key: format!("rule_{id}"),
                    secret: "K_a1b2c3".into(),
                    id,
                    kind: RuleKind::Block,
                    text: format!("text {id}"),
                })
                .collect(),
            files: vec![],
        }
    }

    /// A provider that answers what its body says, as JSON of [`Probabilities`]'s fields.
    struct Made;

    impl FirstLayer for Made {
        const NAME: &'static str = "Made";
        const LIMITS: Limits = Limits {
            leak_fine_at_most: 0.1,
            leak_bad_at_least: 0.9,
            foreign_bad_at_least: 0.9,
            rule_kept_at_most: 0.1,
            rule_broken_at_least: 0.9,
        };
        fn request(_: &Case) -> Result<String, String> {
            Ok(String::new())
        }
        fn probabilities(body: &str, _: &Case) -> Result<Probabilities, String> {
            let v: serde_json::Value = serde_json::from_str(body).map_err(|e| e.to_string())?;
            Ok(Probabilities {
                leak: v["leak"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_f64)
                    .collect(),
                foreign: v["foreign"].as_f64(),
                rules: v["rules"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, p)| Some((k.clone(), p.as_f64()?)))
                    .collect(),
            })
        }
    }

    fn settled(body: &serde_json::Value) -> Result<Answer, String> {
        settle::<Made>(&body.to_string(), &case())
    }

    /// Any provider is read the same way: its own limits, the highest leak, and nothing it leaves out counts as sure.
    #[test]
    fn every_layer_1_provider_is_settled_alike() {
        let a = settled(&serde_json::json!({ "leak": [0.05, 0.95], "foreign": 0.95, "rules": { "rule_1": 0.1 } }))
            .unwrap();
        assert_eq!(a.leak, Some(Says::Bad), "the highest leak counts");
        assert_eq!(a.foreign, Some(Says::Bad));
        assert_eq!(a.rules.get("rule_1"), Some(&Says::Fine));
        assert_eq!(a.rules.get("rule_2"), None, "left out: not sure");
        let a = settled(
            &serde_json::json!({ "leak": [0.5], "rules": { "rule_1": 0.9, "rule_2": 0.5 } }),
        )
        .unwrap();
        assert_eq!(a.leak, Some(Says::Unsure));
        assert_eq!(a.foreign, None);
        assert_eq!(
            (a.rules["rule_1"], a.rules["rule_2"]),
            (Says::Bad, Says::Unsure)
        );
    }

    #[test]
    fn a_layer_1_answer_that_is_not_whole_is_no_answer() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "leak": [] }),
            serde_json::json!({ "leak": [-0.1] }),
            serde_json::json!({ "leak": [0.0, 1.5] }),
            serde_json::json!({ "leak": [0.0], "foreign": 2.0 }),
            serde_json::json!({ "leak": [0.0], "rules": { "rule_1": -1e300 } }),
        ] {
            let err = settled(&bad).unwrap_err();
            assert!(err.starts_with("Made "), "{err}");
        }
    }

    /// The LLM is always there: it is asked about everything layer 1 did not settle, and about all without layer 1.
    #[test]
    fn the_llm_gets_what_layer_1_left_open() {
        let c = case();
        let keys = |f: Fallback| -> (bool, Vec<String>) {
            (f.leak, f.rules.into_iter().map(|r| r.key).collect())
        };
        assert_eq!(
            keys(fallback(&c, None)),
            (true, vec!["rule_1".into(), "rule_2".into()]),
            "no layer 1, or it failed: the LLM checks everything"
        );
        for (leak, asked) in [
            (Says::Fine, false),
            (Says::Bad, false),
            (Says::Unsure, true),
        ] {
            let first = Answer {
                leak: Some(leak),
                rules: [("rule_1".to_owned(), leak)].into(),
                ..Answer::default()
            };
            let (is_leak, rules) = keys(fallback(&c, Some(&first)));
            assert_eq!(is_leak, asked, "{leak:?}");
            let mut open = vec!["rule_2".to_owned()];
            if asked {
                open.insert(0, "rule_1".to_owned());
            }
            assert_eq!(rules, open, "{leak:?}: a rule left out is open");
        }
    }
}
