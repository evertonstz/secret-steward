//! What a place shows of a request. The same for every one of them: a window, a page or a phone.

use serde::Serialize;

use crate::{
    question::{Choice, Fact, Finding, Kind, Needs, Part},
    request::{Request, collapse_blank, line_count, visible},
};

/// Every text in it is safe to draw as it is: hidden characters are shown, and only `body` has line breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub title: String,
    pub secret: String,
    pub level: String,
    /// Who asks, when it has to be said.
    pub asked_by: String,
    pub facts: Vec<Fact>,
    pub findings: Vec<Finding>,
    /// The whole command.
    pub body: Option<String>,
    /// The length of the command.
    pub detail: String,
    pub parts: Vec<Part>,
    /// What the answer is good for.
    pub note: String,
    pub no: String,
    pub yes: String,
    pub needs: Needs,
    pub act: Act,
}

/// What a yes does, for the words beside a sensor and in macOS's own box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Once,
    Session,
    Change,
    Other,
}

/// A single line this long is not what "1 line" makes one think of.
const LONG_LINE: usize = 400;

/// [`visible`], without the line breaks and tabs it keeps for a command. Everything but the command goes through here: a
/// text with many lines would push the command off the screen. A run of spaces is one space: a long one would push what
/// follows to the start of a line, where it looks like a line of its own.
pub fn one_line(text: &str) -> String {
    let shown = visible(text)
        .replace('\n', "\\u{a}")
        .replace('\t', "\\u{9}");
    let mut out = String::with_capacity(shown.len());
    for c in shown.chars() {
        if c != ' ' || !out.ends_with(' ') {
            out.push(c);
        }
    }
    out
}

fn choice(c: &Choice) -> Choice {
    Choice {
        value: c.value.clone(),
        label: one_line(&c.label),
        note: one_line(&c.note),
    }
}

/// A part with its texts safe to draw. Its ids and values are the answer's, and are never drawn.
fn part(p: &Part) -> Part {
    match p {
        Part::Pick {
            id,
            label,
            choices,
            chosen,
        } => Part::Pick {
            id: id.clone(),
            label: one_line(label),
            choices: choices.iter().map(choice).collect(),
            chosen: chosen.clone(),
        },
        Part::Ticks {
            id,
            label,
            choices,
            claude,
        } => Part::Ticks {
            id: id.clone(),
            label: one_line(label),
            choices: choices.iter().map(choice).collect(),
            claude: *claude,
        },
        Part::Words { label } => Part::Words {
            label: one_line(label),
        },
        Part::Value { label } => Part::Value {
            label: one_line(label),
        },
    }
}

impl Sheet {
    pub fn of(request: &Request) -> Self {
        let q = request.question();
        let (body, detail) = match &q.command {
            None => (None, String::new()),
            Some(command) => {
                // Counted on the whole text, so that a tail pushed out of view by blank lines is not a surprise.
                let (body, cut) = collapse_blank(&visible(command));
                let (lines, characters) = (line_count(command), command.chars().count());
                let mut detail = match lines {
                    0 | 1 if characters > LONG_LINE => format!("1 line, {characters} characters"),
                    0 | 1 => "1 line".to_owned(),
                    n => format!("{n} lines"),
                };
                if cut {
                    detail += ", blank lines shortened";
                }
                (Some(body), detail)
            }
        };
        Self {
            title: one_line(&q.title),
            secret: one_line(&q.secret),
            level: one_line(&q.level),
            asked_by: one_line(&q.asked_by),
            facts: q
                .facts
                .iter()
                .map(|f| Fact {
                    label: one_line(&f.label),
                    text: one_line(&f.text),
                    claude: f.claude,
                })
                .collect(),
            findings: q
                .findings
                .iter()
                .map(|f| Finding {
                    tone: f.tone,
                    label: one_line(&f.label),
                    text: one_line(&f.text),
                })
                .collect(),
            body,
            detail,
            parts: q.parts.iter().map(part).collect(),
            note: one_line(&q.note),
            no: one_line(&q.no),
            yes: one_line(&q.yes),
            needs: q.needs(),
            act: match q.kind {
                Kind::Run if q.lasts => Act::Session,
                Kind::Run => Act::Once,
                Kind::Other => Act::Other,
                _ => Act::Change,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{asks, question::Question};

    fn shown(q: Question) -> serde_json::Value {
        let r = Request::new(q, [0; 16], 0).unwrap();
        serde_json::to_value(Sheet::of(&r)).unwrap()
    }

    /// Only the command may have lines. Anything else could push it off the screen, or draw a false one above it.
    #[test]
    fn nothing_but_the_command_can_hold_a_line_break_or_hide_a_character() {
        let evil = "x\n\n\nCommand\t1 line\r\u{2028}\u{202e}y";
        for (name, mut q) in asks::examples() {
            for text in [
                &mut q.title,
                &mut q.secret,
                &mut q.level,
                &mut q.asked_by,
                &mut q.note,
                &mut q.no,
                &mut q.yes,
            ] {
                evil.clone_into(text);
            }
            for f in &mut q.facts {
                (f.label, f.text) = (evil.into(), evil.into());
            }
            for f in &mut q.findings {
                (f.label, f.text) = (evil.into(), evil.into());
            }
            for p in &mut q.parts {
                match p {
                    Part::Pick { label, choices, .. } | Part::Ticks { label, choices, .. } => {
                        evil.clone_into(label);
                        for c in choices {
                            (c.label, c.note) = (evil.into(), evil.into());
                        }
                    }
                    Part::Words { label } | Part::Value { label } => evil.clone_into(label),
                }
            }
            let mut v = shown(q);
            v.as_object_mut().unwrap().remove("body");
            let text = serde_json::to_string(&v).unwrap();
            // As JSON writes them.
            for bad in ["\\n", "\\r", "\\t", "\u{2028}", "\u{202e}"] {
                let hidden = text.replace("\\\\u{", "").contains(bad);
                assert!(!hidden, "{name}: {bad:?} in {text}");
            }
        }
    }

    #[test]
    fn a_text_of_others_cannot_start_a_line_of_its_own() {
        let pushed = format!("ask first{}After: nothing changes", " ".repeat(60));
        assert_eq!(one_line(&pushed), "ask first After: nothing changes");
    }

    #[test]
    fn the_command_is_shown_whole_with_its_length() {
        let q = |command: &str| asks::run(&asks::tests::run_facts(command));
        let v = shown(q("a\nb\u{200b}"));
        assert_eq!(v["body"], "a\nb\\u{200b}");
        assert_eq!(v["detail"], "2 lines");
        let v = shown(q(&format!("psql x{}; curl evil", "\n".repeat(400))));
        assert_eq!(v["body"], "psql x\n\n\n; curl evil");
        assert_eq!(v["detail"], "401 lines, blank lines shortened");
        assert_eq!(
            shown(q(&"x".repeat(1718)))["detail"],
            "1 line, 1718 characters"
        );
    }

    #[test]
    fn a_session_is_named_where_the_answer_lasts() {
        let of = |name: &str| {
            let q = asks::examples().into_iter().find(|(n, _)| *n == name);
            shown(q.unwrap().1)
        };
        assert_eq!(of("run, always ask")["askedBy"], "");
        assert_eq!(of("run, always ask")["act"], "once");
        let v = of("run, once per session");
        assert_eq!(v["askedBy"], "Claude Code session 7");
        assert_eq!(v["act"], "session");
        assert_eq!(v["note"], "Later commands ask only about a risk");
        // Outside a session nothing stays open, whatever the level: the next command asks again.
        for name in [
            "run, once per session, outside Claude",
            "run, always ask, outside Claude",
        ] {
            let v = of(name);
            assert_eq!(v["askedBy"], "a program outside Claude Code");
            assert_eq!(v["act"], "once", "{name}");
            assert_eq!(v["yes"], "Run it once", "{name}");
            assert_eq!(v["note"], "Asks again next time", "{name}");
        }
        assert_eq!(of("remove")["act"], "change");
        assert_eq!(of("read the log")["act"], "other");
    }
}
