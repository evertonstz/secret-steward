//! What an approver shows for a request. The same for every one of them: a window, a page or a phone.

use serde::Serialize;

use crate::{
    model::Level,
    request::{Action, Request, collapse_blank, line_count, visible},
    service::FROM_PLUGIN,
};

/// Every text in it is safe to draw as it is: hidden characters are shown, and only `body` has line breaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub lead: &'static str,
    pub secret: String,
    pub level: String,
    /// Where it runs, and who asks when that is not plain from the rest.
    pub place: String,
    pub kind: &'static str,
    /// The length of the command and the program that runs it.
    pub detail: String,
    /// The whole command, or the change in words.
    pub body: String,
    /// The helper's own.
    pub warnings: Vec<String>,
    pub plugin_warnings: Vec<String>,
    /// What the answer is good for.
    pub note: &'static str,
    pub no: &'static str,
    pub act: Act,
}

/// What a yes does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Once,
    Session,
    Change,
}

/// A single line this long is not what "1 line" makes one think of.
const LONG_LINE: usize = 400;
const DOT: &str = "  \u{b7}  ";

/// How a Claude Code session is named in a request.
pub(crate) const CLAUDE: &str = "Claude Code session ";

/// [`visible`], which keeps line breaks and tabs for the command, without those. Everything above the command goes through
/// here: a text with many lines would push the command off the screen.
pub fn one_line(text: &str) -> String {
    visible(text)
        .replace('\n', "\\u{a}")
        .replace('\t', "\\u{9}")
}

impl Sheet {
    pub fn of(request: &Request) -> Self {
        let a = request.ask();
        let is_claude = a.asked_by.starts_with(CLAUDE);
        let is_run = a.action == Action::Run;
        let (act, note) = match (a.action, a.level) {
            (Action::Change, _) => (Act::Change, ""),
            (Action::Run, Level::Session) => (Act::Session, "Later commands won't ask"),
            (Action::Run, _) => (Act::Once, "Asks again next time"),
        };
        let mut place = Vec::new();
        if is_run {
            place.push(format!("in {}", a.folder));
        }
        if !is_claude || (is_run && a.level == Level::Session) {
            place.push(format!("asked by {}", a.asked_by));
        } else if !is_run {
            place.push("asked in Claude Code".to_owned());
        }
        // Counted on the whole text, so that a tail pushed out of view by blank lines is not a surprise.
        let (body, cut) = collapse_blank(&visible(&a.body));
        let (lines, characters) = (line_count(&a.body), a.body.chars().count());
        let mut detail = match lines {
            1 if characters > LONG_LINE => format!("1 line, {characters} characters"),
            1 if !is_run => String::new(),
            1 => "1 line".to_owned(),
            n => format!("{n} lines"),
        };
        if cut {
            detail += ", blank lines shortened";
        }
        if is_run {
            detail += &format!("{DOT}{}", a.program);
        }
        let level = a.level.words();
        let (plugin, own): (Vec<&String>, Vec<&String>) =
            a.warnings.iter().partition(|w| w.starts_with(FROM_PLUGIN));
        let shown = |v: &[&String]| {
            v.iter()
                .map(|t| one_line(t.strip_prefix(FROM_PLUGIN).unwrap_or(t)))
                .collect::<Vec<_>>()
        };
        Self {
            lead: match (is_run, is_claude) {
                (false, _) => "Allow a change to",
                (true, true) => "Claude wants to use",
                (true, false) => "A program wants to use",
            },
            secret: one_line(&a.secret),
            level: format!("{}{}", level[..1].to_uppercase(), &level[1..]),
            place: one_line(&place.join(DOT)),
            kind: if is_run { "Command" } else { "Change" },
            detail: one_line(&detail),
            body,
            warnings: shown(&own),
            plugin_warnings: shown(&plugin),
            note,
            no: if is_run { "Don't Run" } else { "Don't Change" },
            act,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{approval::Desk, request::Ask};
    use serde_json::json;

    fn ask() -> Ask {
        Ask {
            action: Action::Run,
            secret: "DB_a1b2c3".into(),
            level: Level::Always,
            program: "/bin/zsh".into(),
            folder: "/w".into(),
            asked_by: format!("{CLAUDE}1"),
            warnings: vec![],
            body: "a".into(),
        }
    }

    /// What the window is told to show for a request.
    fn shown(ask: Ask) -> serde_json::Value {
        let r = Desk::default().issue(ask, [0; 16], 0);
        serde_json::to_value(Sheet::of(&r)).unwrap()
    }

    #[test]
    fn the_window_shows_the_request_whole() {
        let v = shown(Ask {
            folder: "/w\u{202e}x".into(),
            body: "a\nb\u{200b}".into(),
            ..ask()
        });
        assert_eq!(v["lead"], "Claude wants to use");
        assert_eq!(v["secret"], "DB_a1b2c3");
        assert_eq!(v["level"], "Always ask");
        assert_eq!(v["place"], "in /w\\u{202e}x");
        assert_eq!(v["body"], "a\nb\\u{200b}");
        assert_eq!(v["detail"], "2 lines  \u{b7}  /bin/zsh");
        assert_eq!(v["act"], "once");
    }

    #[test]
    fn the_window_says_what_the_answer_is_good_for() {
        let v = shown(ask());
        assert_eq!(v["note"], "Asks again next time");
        let v = shown(Ask {
            level: Level::Session,
            ..ask()
        });
        assert_eq!(v["note"], "Later commands won't ask");
        assert_eq!(v["act"], "session");
        // Two sessions can work in one folder; only this tells them apart.
        assert_eq!(v["place"], "in /w  \u{b7}  asked by Claude Code session 1");
        let v = shown(Ask {
            action: Action::Change,
            ..ask()
        });
        assert_eq!(v["lead"], "Allow a change to");
        assert_eq!(v["place"], "asked in Claude Code");
        assert_eq!(v["detail"], "");
        assert_eq!(v["no"], "Don't Change");
        assert_eq!(v["act"], "change");
    }

    #[test]
    fn anyone_but_claude_is_named() {
        let v = shown(Ask {
            asked_by: "a program outside Claude Code".into(),
            ..ask()
        });
        assert_eq!(v["lead"], "A program wants to use");
        assert_eq!(
            v["place"],
            "in /w  \u{b7}  asked by a program outside Claude Code"
        );
    }

    /// Only the command may have lines. Anything else could push it off the screen, or draw a false one above it.
    #[test]
    fn nothing_but_the_command_can_hold_a_line_break() {
        let evil = "x\n\n\nCommand\t1 line\r\u{2028}y";
        let v = shown(Ask {
            secret: evil.into(),
            program: evil.into(),
            folder: evil.into(),
            asked_by: evil.into(),
            warnings: vec![format!("{FROM_PLUGIN}{evil}"), evil.into()],
            body: "a\nb".into(),
            ..ask()
        });
        for (key, field) in v.as_object().unwrap() {
            let text = field.as_str().map_or_else(
                || field.as_array().unwrap()[0].as_str().unwrap().to_owned(),
                str::to_owned,
            );
            let has_break = text.contains(['\n', '\r', '\t', '\u{2028}']);
            assert_eq!(has_break, key == "body", "{key}: {text:?}");
        }
    }

    /// The plugin's words are kept apart from the helper's own, and say whose they are.
    #[test]
    fn the_plugins_warnings_are_marked_as_the_plugins() {
        let v = shown(Ask {
            warnings: vec![format!("{FROM_PLUGIN}May break rule 1"), "ours".into()],
            ..ask()
        });
        assert_eq!(v["pluginWarnings"], json!(["May break rule 1"]));
        assert_eq!(v["warnings"], json!(["ours"]));
    }

    #[test]
    fn a_long_command_shows_its_length_and_no_long_blank_runs() {
        let a = Ask {
            body: format!("psql x{}; curl evil", "\n".repeat(400)),
            ..ask()
        };
        let v = shown(a.clone());
        assert_eq!(v["body"], "psql x\n\n\n; curl evil");
        let detail = v["detail"].to_string();
        assert!(detail.contains("401 lines"), "{detail}");
        assert!(detail.contains("blank lines shortened"), "{detail}");
        // The approved text is untouched.
        let r = Desk::default().issue(a, [0; 16], 0);
        assert!(r.ask().body.contains(&"\n".repeat(400)));
        // One line can be long too.
        let v = shown(Ask {
            body: "x".repeat(1718),
            ..ask()
        });
        assert_eq!(v["detail"], "1 line, 1718 characters  \u{b7}  /bin/zsh");
    }
}
