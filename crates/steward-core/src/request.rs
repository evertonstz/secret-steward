//! The one text that is shown, approved and run (D50).

use sha2::{Digest, Sha256};

use crate::{Fail, model::Level};

const HEAD: &str = "secret-steward request v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Run a command with the secret.
    Run,
    /// Make a change that loosens the secret's protection.
    Change,
}

impl Action {
    fn word(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Change => "change",
        }
    }
}

/// What the person is asked. `body` is the command of a run, or the change in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub action: Action,
    pub secret: String,
    pub level: Level,
    pub program: String,
    pub folder: String,
    pub asked_by: String,
    pub warnings: Vec<String>,
    pub body: String,
}

/// An [`Ask`] with its nonce and end time, fixed as text. Its fields are only readable: the text is the truth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    ask: Ask,
    expires: u64,
    text: String,
}

impl Request {
    pub(crate) fn new(ask: Ask, nonce: [u8; 16], expires: u64) -> Self {
        let nonce: String = nonce.iter().map(|b| format!("{b:02x}")).collect();
        let mut text = format!(
            "{HEAD}\naction: {}\nsecret: {}\nlevel: {}\nprogram: {}\nfolder: {}\nasked-by: {}\nlines: {}\nnonce: {nonce}\nexpires: {expires}\n",
            ask.action.word(),
            one_line(&ask.secret),
            level_word(ask.level),
            one_line(&ask.program),
            one_line(&ask.folder),
            one_line(&ask.asked_by),
            line_count(&ask.body),
        );
        for w in &ask.warnings {
            text.push_str("warning: ");
            text.push_str(&one_line(w));
            text.push('\n');
        }
        text.push_str("command:\n");
        text.push_str(&ask.body);
        Self { ask, expires, text }
    }

    /// Reads a request back from its text. What runs is taken from here, never from what was asked before.
    pub fn parse(text: &str) -> Result<Self, Fail> {
        let bad = || Fail::internal("The request text could not be read.");
        let (head, body) = text.split_once("\ncommand:\n").ok_or_else(bad)?;
        let mut lines = head.lines();
        if lines.next() != Some(HEAD) {
            return Err(bad());
        }
        let mut field = |name: &str| -> Result<String, Fail> {
            lines
                .next()
                .and_then(|l| l.strip_prefix(name))
                .and_then(|l| l.strip_prefix(": "))
                .map(unescape)
                .ok_or_else(bad)
        };
        let action = match field("action")?.as_str() {
            "run" => Action::Run,
            "change" => Action::Change,
            _ => return Err(bad()),
        };
        let secret = field("secret")?;
        let level = match field("level")?.as_str() {
            "open" => Level::Open,
            "session" => Level::Session,
            "always" => Level::Always,
            _ => return Err(bad()),
        };
        let program = field("program")?;
        let folder = field("folder")?;
        let asked_by = field("asked-by")?;
        let count: usize = field("lines")?.parse().map_err(|_| bad())?;
        field("nonce")?;
        let expires = field("expires")?.parse().map_err(|_| bad())?;
        let warnings = lines
            .map(|l| l.strip_prefix("warning: ").map(unescape).ok_or_else(bad))
            .collect::<Result<_, _>>()?;
        if count != line_count(body) {
            return Err(bad());
        }
        let ask = Ask {
            action,
            secret,
            level,
            program,
            folder,
            asked_by,
            warnings,
            body: body.to_owned(),
        };
        Ok(Self {
            ask,
            expires,
            text: text.to_owned(),
        })
    }

    pub fn ask(&self) -> &Ask {
        &self.ask
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn expires(&self) -> u64 {
        self.expires
    }
    /// SHA-256 of the exact text: an answer is for this and nothing else.
    pub fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.text.as_bytes()).into()
    }
}

fn level_word(level: Level) -> &'static str {
    match level {
        Level::Open => "open",
        Level::Session => "session",
        Level::Always => "always",
    }
}

/// Characters that hide, reorder text or imitate a space: controls, line separators, direction marks, zero-width ones and
/// those drawn as nothing or as a blank (a shell does not split words at such a blank). The plugin has the same list in
/// `plugin/hooks/lib/visible.ts`.
pub(crate) fn is_hidden(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{890}'..='\u{891}'
                | '\u{8e2}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{16fe4}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d159}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

fn escape_into(out: &mut String, c: char) {
    use std::fmt::Write as _;
    // Writing to a String cannot fail.
    let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
}

/// One line, readable back: a backslash is doubled and a hidden character becomes `\u{..}`.
fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            c if is_hidden(c) => escape_into(&mut out, c),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(r) = rest.strip_prefix('\\') {
            out.push('\\');
            rest = r;
        } else if let Some((hex, r)) = rest.strip_prefix("u{").and_then(|r| r.split_once('}')) {
            if let Some(c) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                out.push(c);
            }
            rest = r;
        }
    }
    out.push_str(rest);
    out
}

/// How many lines a command has. The window shows it so that a long text cannot hide its tail without being noticed.
pub fn line_count(body: &str) -> usize {
    body.lines().count()
}

/// For display only: more than two blank lines in a row become two. The approved text keeps every byte; the second value
/// says whether anything was left out of what is shown.
pub fn collapse_blank(body: &str) -> (String, bool) {
    let mut out = Vec::new();
    let (mut blanks, mut cut) = (0, false);
    for line in body.split('\n') {
        if line.trim().is_empty() {
            blanks += 1;
            if blanks > 2 {
                cut = true;
                continue;
            }
        } else {
            blanks = 0;
        }
        out.push(line);
    }
    (out.join("\n"), cut)
}

/// The text of a window: like the original, with every hidden character but newline and tab made visible.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) && c != '\n' && c != '\t' {
            escape_into(&mut out, c);
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    pub(crate) fn ask() -> Ask {
        Ask {
            action: Action::Run,
            secret: "DB_URL_a1b2c3".into(),
            level: Level::Always,
            program: "/bin/zsh".into(),
            folder: "/work/repo".into(),
            asked_by: "Claude Code session 7".into(),
            warnings: vec!["May break rule 5".into()],
            body: "psql \"$DB_URL_a1b2c3\" \\\n  -c 'select 1'".into(),
        }
    }

    #[test]
    fn the_text_reads_back_as_the_same_request() {
        let r = Request::new(ask(), [7; 16], 99);
        assert_eq!(Request::parse(r.text()).unwrap(), r);
    }

    #[test]
    fn a_command_cannot_imitate_a_field() {
        let mut a = ask();
        a.body = "echo\ncommand:\nrm".into();
        a.folder = "/x\ncommand:\nevil".into();
        let r = Request::new(a.clone(), [1; 16], 1);
        assert_eq!(Request::parse(r.text()).unwrap().ask(), &a);
    }

    #[test]
    fn hidden_characters_are_shown() {
        assert_eq!(
            visible("a\u{202e}b\u{200b}\u{1b}[2J\n\tc"),
            "a\\u{202e}b\\u{200b}\\u{1b}[2J\n\tc"
        );
        // Drawn as a blank or as nothing, but no shell splits words there.
        for blank in [
            '\u{a0}',
            '\u{3000}',
            '\u{3164}',
            '\u{115f}',
            '\u{2800}',
            '\u{fff0}',
            '\u{1d173}',
            '\u{1bca0}',
            '\u{e0041}',
        ] {
            assert_eq!(
                visible(&format!("git{blank}status")),
                format!("git\\u{{{:x}}}status", u32::from(blank))
            );
        }
    }

    #[test]
    fn the_text_states_how_many_lines_the_command_has() {
        let mut a = ask();
        a.body = "a\nb\n\n\nc".into();
        let r = Request::new(a, [1; 16], 1);
        assert!(r.text().contains("\nlines: 5\n"), "{}", r.text());
        assert_eq!(line_count(""), 0);
        assert_eq!(line_count("one"), 1);
        assert_eq!(line_count("one\r\ntwo\n"), 2);
        // A text that says another number is not a request.
        let lied = r.text().replace("lines: 5", "lines: 2");
        assert!(Request::parse(&lied).is_err());
    }

    #[test]
    fn long_runs_of_blank_lines_are_shortened_only_for_display() {
        assert_eq!(collapse_blank("a\n\n\nb"), ("a\n\n\nb".to_owned(), false));
        let long = format!("psql x{}; curl evil", "\n".repeat(300));
        let (shown, cut) = collapse_blank(&long);
        assert!(cut);
        assert_eq!(shown, "psql x\n\n\n; curl evil");
        assert!(shown.lines().count() <= 4);
        let (shown, _) = collapse_blank("a\n \t\n\n  \nb");
        assert_eq!(
            shown.lines().count(),
            4,
            "blank means only white space: {shown:?}"
        );
        // The request itself keeps every byte.
        let mut a = ask();
        a.body = long.clone();
        assert_eq!(
            Request::parse(Request::new(a, [2; 16], 1).text())
                .unwrap()
                .ask()
                .body,
            long
        );
    }

    proptest! {
        #[test]
        fn any_fields_survive(folder in ".*", warning in ".*", body in "(?s).*", secret in ".*") {
            let a = Ask { folder, warnings: vec![warning], body, secret, ..ask() };
            let r = Request::new(a, [3; 16], 5);
            prop_assert_eq!(Request::parse(r.text()).unwrap(), r);
        }

        #[test]
        fn one_changed_byte_changes_the_hash(at in 0usize..200, bit in 0u8..7) {
            let r = Request::new(ask(), [7; 16], 99);
            let mut bytes = r.text().as_bytes().to_vec();
            let i = at % bytes.len();
            bytes[i] ^= 1 << bit;
            prop_assert_ne!(<[u8; 32]>::from(Sha256::digest(&bytes)), r.hash());
        }
    }
}
