//! What the answers of all checkers come to. The only place that combines them.

use steward_core::{
    check::{Refusal, Verdict},
    model::RuleKind,
    question::{Finding, Tone},
};

use crate::{
    case::{Answer, Case, CaseRule, Says},
    claude::one_line,
    files::Unread,
};

/// How much of a checker's own words a finding holds.
const WHY_MAX: usize = 200;

/// An outside checker and what it said.
#[derive(Debug, Clone)]
pub struct Other {
    pub name: String,
    /// The person trusts it: it may also clear what the others are not sure of (D79).
    pub is_trusted: bool,
    pub said: Result<Answer, String>,
}

/// Everything that was asked. `None`: it was not asked, or layer 1 is not there (D17).
#[derive(Debug, Clone, Default)]
pub struct Heard {
    pub first: Option<Answer>,
    /// Why layer 1 did not answer, when it was asked.
    pub first_failed: Option<String>,
    pub leak: Option<Result<Answer, String>>,
    pub rules: Option<Result<Answer, String>>,
    pub others: Vec<Other>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    pub verdict: Verdict,
    /// What no check read. It asks nobody by itself, and stands in every window that opens.
    pub notes: Vec<Finding>,
    /// A checker failed. The answer holds for this one command; the next one asks again.
    pub is_partial: bool,
}

/// Whether layer 2 has to look for a leak: only when layer 1 is not sure (D8, D115).
pub fn needs_second_look(first: Option<&Answer>) -> bool {
    !matches!(first.and_then(|a| a.leak), Some(Says::Fine | Says::Bad))
}

/// The rules layer 2 has to judge: those layer 1 is not sure of, and all of them without layer 1 (D8, D17, D115).
pub fn open_rules(case: &Case, first: Option<&Answer>) -> Vec<CaseRule> {
    case.rules
        .iter()
        .filter(|r| {
            !matches!(
                first.and_then(|a| a.rules.get(&r.key)),
                Some(Says::Fine | Says::Bad)
            )
        })
        .cloned()
        .collect()
}

fn finding(tone: Tone, label: impl Into<String>, text: impl Into<String>) -> Finding {
    Finding {
        tone,
        label: label.into(),
        text: text.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfRule {
    Kept,
    Broken,
    /// Layer 2 alone says broken while layer 1 failed: it asks.
    MayBreak,
    Unclear,
}

/// Layer 1 settles a rule alone when it is sure, kept or broken; layer 2 judges the rest (D8, D115, D116). The limits at which
/// layer 1 is sure were measured (`bench/README.md`).
fn of_rule(first: Option<Says>, second: Option<Says>) -> OfRule {
    let sure = |says: Option<Says>| match says {
        Some(Says::Fine) => Some(OfRule::Kept),
        Some(Says::Bad) => Some(OfRule::Broken),
        Some(Says::Unsure) | None => None,
    };
    sure(first).or(sure(second)).unwrap_or(OfRule::Unclear)
}

fn rule_label(r: &CaseRule) -> String {
    format!("rule {} ({})", r.id, r.kind.word())
}

impl Heard {
    /// What a trusted checker is sure is fine.
    fn is_cleared(&self, what: impl Fn(&Answer) -> Option<Says>) -> bool {
        self.others
            .iter()
            .filter(|o| o.is_trusted)
            .filter_map(|o| o.said.as_ref().ok())
            .any(|a| what(a) == Some(Says::Fine))
    }

    fn leak_finding(&self) -> Option<Finding> {
        let first = self.first.as_ref().and_then(|a| a.leak);
        let says = match (first, &self.leak) {
            (Some(sure @ (Says::Fine | Says::Bad)), _) => Ok(sure),
            (_, Some(Ok(a))) => Ok(a.leak.unwrap_or(Says::Unsure)),
            (_, Some(Err(why))) => Err(why.as_str()),
            (_, None) => Err("nobody looked"),
        };
        let found = match says {
            Ok(Says::Fine) => return None,
            Ok(Says::Bad) => {
                return Some(finding(
                    Tone::Bad,
                    "May leak",
                    "It may show or save the value where Claude can read it, or send it to another host.",
                ));
            }
            Ok(Says::Unsure) => finding(
                Tone::Unsure,
                "Not sure",
                "The checks cannot tell whether it shows, saves or sends the value.",
            ),
            Err(why) => finding(
                Tone::Unsure,
                "Could not check",
                format!("Whether it leaks the value: {}.", one_line(why, WHY_MAX)),
            ),
        };
        (!self.is_cleared(|a| a.leak)).then_some(found)
    }

    fn rule_findings(&self, case: &Case) -> Vec<Finding> {
        let cleared = |r: &CaseRule| self.is_cleared(|a| a.rules.get(&r.key).copied());
        let open = open_rules(case, self.first.as_ref());
        // Layer 2 failed or was not asked about the rules layer 1 left open: they are all unsure then. That is no finding
        // about any of them: it says that the check failed.
        let failed = match &self.rules {
            Some(Ok(_)) => None,
            _ if open.iter().all(cleared) => None,
            Some(Err(why)) => Some(why.as_str()),
            None => Some("nobody looked"),
        };
        let text = |r: &CaseRule| {
            if case.secrets.len() > 1 {
                format!("{} ({})", r.text, r.secret)
            } else {
                r.text.clone()
            }
        };
        let mut found: Vec<Finding> = case
            .rules
            .iter()
            .filter_map(|r| {
                let (tone, label) = match self.of(r) {
                    OfRule::Kept => return None,
                    OfRule::Unclear if cleared(r) || failed.is_some() => return None,
                    OfRule::Unclear => (Tone::Unsure, "May not follow"),
                    OfRule::Broken | OfRule::MayBreak => (Tone::Bad, "May break"),
                };
                let text = format!("{}: {}", rule_label(r), text(r));
                Some(finding(tone, label, text))
            })
            .collect();
        found.extend(failed.map(|why| {
            finding(
                Tone::Unsure,
                "Could not check",
                format!("Whether it follows the rules: {}.", one_line(why, WHY_MAX)),
            )
        }));
        found
    }

    fn of(&self, r: &CaseRule) -> OfRule {
        let first = self
            .first
            .as_ref()
            .and_then(|a| a.rules.get(&r.key))
            .copied();
        let second = match &self.rules {
            Some(Ok(a)) => a.rules.get(&r.key).copied(),
            _ => None,
        };
        let of = of_rule(first, second);
        // Layer 1 was asked and said nothing: layer 2 alone does not refuse then, it asks.
        if of == OfRule::Broken && first.is_none() && self.first_failed.is_some() {
            return OfRule::MayBreak;
        }
        of
    }

    fn refusal(&self, case: &Case) -> Option<Refusal> {
        if let Some(r) = case
            .rules
            .iter()
            .find(|r| r.kind == RuleKind::Block && self.of(r) == OfRule::Broken)
        {
            return Some(Refusal::Rule {
                name: r.secret.clone(),
                id: r.id,
                text: r.text.clone(),
            });
        }
        // An unrelated host needs no rule, but only a clear case refuses: an address in the command, and layer 1 sure of
        // it (D116). Copying to the clipboard looks the same to layer 1, and the person does it on purpose.
        (case.command.contains("://")
            && self
                .first
                .as_ref()
                .is_some_and(|a| a.foreign == Some(Says::Bad)))
        .then(|| Refusal::Foreign {
            names: case.secrets.iter().map(|s| s.name.clone()).collect(),
        })
    }
}

/// An outside checker never refuses, and any doubt of it is asked about (D79, D95, D98). One that leaves a question open
/// is not sure.
fn other_finding(case: &Case, other: &Other) -> Option<Finding> {
    let answer = match &other.said {
        Ok(a) => a,
        Err(why) => {
            return Some(finding(
                Tone::Unsure,
                other.name.clone(),
                format!("It could not check: {}.", one_line(why, WHY_MAX)),
            ));
        }
    };
    let of_rules = case
        .rules
        .iter()
        .map(|r| (Some(r), answer.rules.get(&r.key).copied()));
    let all: Vec<(Option<&CaseRule>, Says)> = std::iter::once((None, answer.leak))
        .chain(of_rules)
        .map(|(r, says)| (r, says.unwrap_or(Says::Unsure)))
        .collect();
    let first = |wanted: Says| all.iter().find(|(_, says)| *says == wanted);
    let (tone, (rule, _)) = first(Says::Bad)
        .map(|f| (Tone::Bad, f))
        .or_else(|| first(Says::Unsure).map(|f| (Tone::Unsure, f)))?;
    let what = match (tone, rule) {
        (Tone::Bad, Some(r)) => format!("It says this may break rule {}.", r.id),
        (Tone::Bad, None) => "It says this may leak the value.".to_owned(),
        (_, Some(r)) => format!("It is not sure about rule {}.", r.id),
        (_, None) => "It is not sure whether this leaks the value.".to_owned(),
    };
    let why = answer
        .why
        .as_deref()
        .map(|w| one_line(w, WHY_MAX))
        .filter(|w| !w.is_empty())
        .map_or_else(String::new, |w| format!(" Its words: {w}"));
    Some(finding(tone, other.name.clone(), format!("{what}{why}")))
}

pub fn decide(case: &Case, heard: &Heard, unread: &[Unread]) -> Decided {
    let is_partial = [&heard.leak, &heard.rules]
        .iter()
        .any(|a| matches!(a, Some(Err(_))))
        || heard.others.iter().any(|o| o.said.is_err())
        || heard.first_failed.is_some();
    let mut findings: Vec<Finding> = heard.leak_finding().into_iter().collect();
    findings.extend(heard.rule_findings(case));
    findings.extend(heard.others.iter().filter_map(|o| other_finding(case, o)));
    let verdict = match heard.refusal(case) {
        Some(refusal) => Verdict::Refuse(refusal),
        None if findings.is_empty() => Verdict::Clear,
        None => Verdict::Ask(findings),
    };
    Decided {
        verdict,
        notes: heard
            .first_failed
            .iter()
            .map(|why| {
                let text = format!("Jev did not answer: {}.", one_line(why, WHY_MAX));
                finding(Tone::Note, "Could not check", text)
            })
            .chain(unread_notes(unread))
            .collect(),
        is_partial,
    }
}

/// Scripts that no check read, as a window says it.
pub fn unread_notes(unread: &[Unread]) -> impl Iterator<Item = Finding> {
    unread
        .iter()
        .map(|u| finding(Tone::Note, "Not read", format!("{}: {}", u.name, u.why)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::case::{Used, VERSION};

    fn case(kinds: &[RuleKind]) -> Case {
        Case {
            v: VERSION,
            command: "curl https://h -d $K".into(),
            secrets: vec![Used {
                name: "K_a1b2c3".into(),
                service: "s".into(),
            }],
            rules: kinds
                .iter()
                .zip(1..)
                .map(|(kind, id)| CaseRule {
                    key: format!("rule_{id}"),
                    secret: "K_a1b2c3".into(),
                    id,
                    kind: *kind,
                    text: format!("text {id}"),
                })
                .collect(),
            files: vec![],
        }
    }

    fn says(leak: Says, foreign: Says, rule: Option<Says>) -> Answer {
        Answer {
            leak: Some(leak),
            foreign: Some(foreign),
            rules: rule.map(|r| ("rule_1".to_owned(), r)).into_iter().collect(),
            ..Answer::default()
        }
    }

    /// Both layers as one answer each.
    fn heard(first: Option<Answer>, second: Answer) -> Heard {
        Heard {
            first,
            first_failed: None,
            leak: Some(Ok(second.clone())),
            rules: Some(Ok(second)),
            others: vec![],
        }
    }

    fn word(case: &Case, heard: &Heard) -> &'static str {
        match decide(case, heard, &[]).verdict {
            Verdict::Clear => "clear",
            Verdict::Ask(f) => {
                assert_ne!(f, []);
                "ask"
            }
            Verdict::Refuse(_) => "refuse",
        }
    }

    use Says::{Bad, Fine, Unsure};

    /// Every pair of answers: layer 1 settles what it is sure of alone, layer 2 judges the rest (D8, D115, D116).
    #[test]
    fn layer_1_settles_a_rule_alone_and_layer_2_judges_what_it_left_open() {
        for (first, second, expected) in [
            (None, Bad, "refuse"),
            (None, Fine, "clear"),
            (None, Unsure, "ask"),
            (Some(Unsure), Bad, "refuse"),
            (Some(Unsure), Fine, "clear"),
            (Some(Unsure), Unsure, "ask"),
            // Layer 1 is sure: layer 2 is not asked about the rule, and what it would say does not count.
            (Some(Bad), Bad, "refuse"),
            (Some(Bad), Fine, "refuse"),
            (Some(Bad), Unsure, "refuse"),
            (Some(Fine), Bad, "clear"),
            (Some(Fine), Fine, "clear"),
            (Some(Fine), Unsure, "clear"),
        ] {
            let first_answer = Some(says(Fine, Fine, first));
            let h = heard(first_answer, says(Fine, Fine, Some(second)));
            assert_eq!(
                word(&case(&[RuleKind::Block]), &h),
                expected,
                "{first:?} {second:?}"
            );
            let softer = if expected == "refuse" {
                "ask"
            } else {
                expected
            };
            assert_eq!(
                word(&case(&[RuleKind::Ask]), &h),
                softer,
                "{first:?} {second:?}"
            );
        }
    }

    /// Layer 2 is not asked when layer 1 settled every rule, and a rule layer 1 calls broken still refuses.
    #[test]
    fn a_rule_layer_1_calls_broken_refuses_without_layer_2() {
        let mut first = says(Fine, Fine, Some(Bad));
        first.rules.insert("rule_2".into(), Fine);
        let c = case(&[RuleKind::Block, RuleKind::Block]);
        assert_eq!(open_rules(&c, Some(&first)), []);
        let alone = Heard {
            first: Some(first),
            leak: None,
            rules: None,
            ..Heard::default()
        };
        assert_eq!(word(&c, &alone), "refuse");
        assert_eq!(
            word(&case(&[RuleKind::Ask, RuleKind::Block]), &alone),
            "ask"
        );
    }

    #[test]
    fn layer_2_judges_only_the_rules_layer_1_left_open() {
        let c = case(&[RuleKind::Block, RuleKind::Block, RuleKind::Ask]);
        let keys = |first: Option<&Answer>| -> Vec<String> {
            open_rules(&c, first).into_iter().map(|r| r.key).collect()
        };
        assert_eq!(
            keys(None),
            ["rule_1", "rule_2", "rule_3"],
            "no layer 1: all of them"
        );
        let mut first = says(Fine, Fine, Some(Fine));
        first.rules.insert("rule_2".into(), Unsure);
        first.rules.insert("rule_3".into(), Bad);
        assert_eq!(
            keys(Some(&first)),
            ["rule_2"],
            "a rule layer 1 is sure of is settled"
        );
        let mut partial = says(Fine, Fine, Some(Fine));
        partial.rules.clear();
        assert_eq!(
            keys(Some(&partial)).len(),
            3,
            "a rule layer 1 left out is open"
        );
        // Every rule cleared: layer 2 is not asked, and that is no doubt.
        let all = Heard {
            first: Some(says(Fine, Fine, Some(Fine))),
            ..Heard::default()
        };
        assert_eq!(
            open_rules(&case(&[RuleKind::Block]), all.first.as_ref()),
            []
        );
        assert_eq!(word(&case(&[RuleKind::Block]), &all), "clear");
    }

    #[test]
    fn layer_1_settles_clear_leaks_and_layer_2_the_rest() {
        let c = case(&[]);
        for (first, second, expected, looks) in [
            (Some(Fine), Bad, "clear", false),
            (Some(Bad), Fine, "ask", false),
            (Some(Unsure), Fine, "clear", true),
            (Some(Unsure), Unsure, "ask", true),
            (Some(Unsure), Bad, "ask", true),
            (None, Fine, "clear", true),
            (None, Bad, "ask", true),
        ] {
            let first = first.map(|f| says(f, Fine, None));
            assert_eq!(needs_second_look(first.as_ref()), looks);
            assert_eq!(word(&c, &heard(first, says(second, Fine, None))), expected);
        }
    }

    /// Layer 1 refuses an unrelated host alone when the command has an address; layer 2 alone never does (D116).
    #[test]
    fn an_unrelated_host_refuses_when_layer_1_sees_it_and_the_command_has_an_address() {
        let jev = heard(Some(says(Bad, Bad, None)), says(Bad, Fine, None));
        assert!(!needs_second_look(jev.first.as_ref()));
        assert_eq!(word(&case(&[]), &jev), "refuse");
        let unsure = heard(Some(says(Unsure, Bad, None)), says(Fine, Fine, None));
        assert_eq!(word(&case(&[]), &unsure), "refuse");
        let mut local = case(&[]);
        local.command = "pbcopy".into();
        assert_eq!(word(&local, &jev), "ask");
        assert!(!needs_second_look(jev.first.as_ref()));
        for one in [
            heard(None, says(Bad, Bad, None)),
            heard(Some(says(Bad, Fine, None)), says(Bad, Bad, None)),
        ] {
            assert_eq!(word(&case(&[]), &one), "ask");
        }
    }

    #[test]
    fn what_failed_or_was_never_asked_asks() {
        let c = case(&[RuleKind::Block]);
        assert_eq!(word(&c, &Heard::default()), "ask");
        let mut late = heard(None, says(Fine, Fine, Some(Bad)));
        assert_eq!(
            word(&c, &late),
            "refuse",
            "without a key layer 2 decides alone"
        );
        late.first_failed = Some("late".into());
        let decided = decide(&c, &late, &[]);
        assert!(decided.is_partial && matches!(decided.verdict, Verdict::Ask(_)));
        assert_eq!(decided.notes[0].text, "Jev did not answer: late.");
        let mut h = heard(
            Some(says(Unsure, Fine, Some(Unsure))),
            says(Fine, Fine, Some(Fine)),
        );
        assert_eq!(word(&c, &h), "clear");
        h.leak = Some(Err("late".into()));
        assert!(decide(&c, &h, &[]).is_partial);
        assert_eq!(word(&c, &h), "ask");
        h.leak = Some(Ok(says(Fine, Fine, None)));
        h.rules = Some(Err("late".into()));
        assert_eq!(word(&c, &h), "ask");
        h.rules = Some(Ok(Answer::default()));
        assert_eq!(word(&c, &h), "ask", "an answer without the rule");
    }

    fn other(is_trusted: bool, said: Result<Answer, String>) -> Other {
        Other {
            name: "mine".into(),
            is_trusted,
            said,
        }
    }

    #[test]
    fn an_outside_checker_stops_and_only_a_trusted_one_clears() {
        let c = case(&[RuleKind::Block]);
        let content = heard(
            Some(says(Fine, Fine, Some(Fine))),
            says(Fine, Fine, Some(Fine)),
        );
        let doubt = heard(
            Some(says(Unsure, Fine, None)),
            says(Unsure, Fine, Some(Unsure)),
        );
        let fine = || Ok(says(Fine, Fine, Some(Fine)));
        let with = |h: &Heard, o: Other| {
            let mut h = h.clone();
            h.others.push(o);
            word(&c, &h)
        };
        for is_trusted in [false, true] {
            assert_eq!(with(&content, other(is_trusted, fine())), "clear");
            // Bad, not sure, silent about the rule, silent about all, broken: never a refusal, always a question.
            for said in [
                Ok(says(Bad, Bad, Some(Bad))),
                Ok(says(Fine, Fine, Some(Unsure))),
                Ok(says(Fine, Fine, None)),
                Ok(Answer::default()),
                Err("it crashed".into()),
            ] {
                assert_eq!(with(&content, other(is_trusted, said)), "ask");
            }
        }
        assert_eq!(with(&doubt, other(false, fine())), "ask");
        assert_eq!(with(&doubt, other(true, fine())), "clear");
        // What a built-in checker calls bad is not cleared by anyone.
        let bad = heard(Some(says(Bad, Fine, None)), says(Bad, Fine, Some(Fine)));
        assert_eq!(with(&bad, other(true, fine())), "ask");
        let broken = heard(None, says(Fine, Fine, Some(Bad)));
        assert_eq!(with(&broken, other(true, fine())), "refuse");
    }

    #[test]
    fn a_question_names_the_checker_and_what_was_not_read() {
        let mut h = heard(None, says(Fine, Fine, None));
        let why = Some("odd\nline\u{202e}".to_owned());
        h.others.push(other(
            false,
            Ok(Answer {
                leak: Some(Bad),
                why,
                rules: BTreeMap::new(),
                ..Answer::default()
            }),
        ));
        let unread = [Unread {
            name: "run".into(),
            why: "w".into(),
        }];
        let decided = decide(&case(&[]), &h, &unread);
        let Verdict::Ask(f) = decided.verdict else {
            panic!("not asked")
        };
        assert_eq!((f[0].label.as_str(), f[0].tone), ("mine", Tone::Bad));
        assert_eq!(
            f[0].text,
            "It says this may leak the value. Its words: odd line\\u{202e}"
        );
        let notes = decided.notes;
        assert_eq!(
            (notes[0].tone, notes[0].text.as_str()),
            (Tone::Note, "run: w")
        );
        let content = heard(None, says(Fine, Fine, None));
        let decided = decide(&case(&[]), &content, &unread);
        assert_eq!((decided.verdict, decided.notes.len()), (Verdict::Clear, 1));
    }
}
