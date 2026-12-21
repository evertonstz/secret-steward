//! The one text that is shown, approved and run (D50).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Fail, question::Question};

const VERSION: u32 = 2;

/// A question with its number and end time, as text. An unknown field or part makes it unreadable: nobody may approve
/// what they were not shown.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    v: u32,
    nonce: String,
    expires: u64,
    question: Question,
}

/// A [`Question`] fixed as text. Its fields are only readable: the text is the truth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    question: Question,
    expires: u64,
    text: String,
}

impl Request {
    pub(crate) fn new(question: Question, nonce: [u8; 16], expires: u64) -> Result<Self, Fail> {
        let written = Written {
            v: VERSION,
            nonce: nonce.iter().map(|b| format!("{b:02x}")).collect(),
            expires,
            question,
        };
        let text = serde_json::to_string(&written)
            .map_err(|_| Fail::internal("The request could not be written."))?;
        Ok(Self {
            question: written.question,
            expires,
            text,
        })
    }

    /// Reads a request back from its text. What runs is taken from here, never from what was asked before.
    pub fn parse(text: &str) -> Result<Self, Fail> {
        let bad = || Fail::internal("The request text could not be read.");
        let written: Written = serde_json::from_str(text).map_err(|_| bad())?;
        if written.v != VERSION {
            return Err(bad());
        }
        Ok(Self {
            question: written.question,
            expires: written.expires,
            text: text.to_owned(),
        })
    }

    pub fn question(&self) -> &Question {
        &self.question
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

/// Characters that hide, reorder text or imitate a space: controls, line separators, direction marks, zero-width ones and
/// those drawn as nothing or as a blank (a shell does not split words at such a blank). The plugin has the same list in
/// `plugin/hooks/lib/visible.ts`. A table and not `regex`: the core takes no regex engine (D102). A test compares it with
/// the class `[\p{Cc}\p{Cf}\p{Z}\p{Default_Ignorable_Code_Point}]`, written down for every code point.
pub fn is_hidden(c: char) -> bool {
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
    use crate::asks;
    use proptest::prelude::*;

    pub(crate) fn run(command: &str) -> Question {
        asks::run(&asks::tests::run_facts(command))
    }

    #[test]
    fn the_text_reads_back_as_the_same_request() {
        let r = Request::new(run("psql \"$DB\" \\\n  -c 'x'"), [7; 16], 99).unwrap();
        assert_eq!(Request::parse(r.text()).unwrap(), r);
    }

    #[test]
    fn a_request_of_another_version_or_with_more_in_it_is_not_read() {
        let r = Request::new(run("a"), [7; 16], 99).unwrap();
        assert!(Request::parse(&r.text().replacen("\"v\":2", "\"v\":3", 1)).is_err());
        assert!(Request::parse(&r.text().replacen('{', "{\"danger\":\"x\",", 1)).is_err());
        assert!(Request::parse("").is_err());
    }

    /// The class named at [`is_hidden`], without the plain space, as Unicode 18 has it (listed with `node`, 2026-12-21).
    #[rustfmt::skip]
    const CLASS: [(u32, u32); 32] = [
        (0x0, 0x1f),
        (0x7f, 0xa0),
        (0xad, 0xad),
        (0x34f, 0x34f),
        (0x600, 0x605),
        (0x61c, 0x61c),
        (0x6dd, 0x6dd),
        (0x70f, 0x70f),
        (0x890, 0x891),
        (0x8e2, 0x8e2),
        (0x115f, 0x1160),
        (0x1680, 0x1680),
        (0x17b4, 0x17b5),
        (0x180b, 0x180f),
        (0x2000, 0x200f),
        (0x2028, 0x202f),
        (0x205f, 0x206f),
        (0x3000, 0x3000),
        (0x3164, 0x3164),
        (0xfe00, 0xfe0f),
        (0xfeff, 0xfeff),
        (0xffa0, 0xffa0),
        (0xfff0, 0xfffb),
        (0x110bd, 0x110bd),
        (0x110cd, 0x110cd),
        (0x13430, 0x1343f),
        (0x1bca0, 0x1bca3),
        (0x1d173, 0x1d17a),
        (0xe0000, 0xe0fff),
        // Not in the class, but fonts draw them as an empty cell.
        (0x2800, 0x2800),
        (0x16fe4, 0x16fe4),
        (0x1d159, 0x1d159),
    ];

    #[test]
    fn every_hidden_character_is_known() {
        for c in '\0'..=char::MAX {
            let n = u32::from(c);
            let wanted = CLASS.iter().any(|(from, to)| (*from..=*to).contains(&n));
            assert_eq!(is_hidden(c), wanted, "U+{n:04X}");
        }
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
    fn long_runs_of_blank_lines_are_shortened_only_for_display() {
        assert_eq!(collapse_blank("a\n\n\nb"), ("a\n\n\nb".to_owned(), false));
        let long = format!("psql x{}; curl evil", "\n".repeat(300));
        let (shown, cut) = collapse_blank(&long);
        assert!(cut);
        assert_eq!(shown, "psql x\n\n\n; curl evil");
        let (shown, _) = collapse_blank("a\n \t\n\n  \nb");
        assert_eq!(line_count(&shown), 4, "blank means only white space");
        // The request itself keeps every byte.
        let r = Request::new(run(&long), [2; 16], 1).unwrap();
        let back = Request::parse(r.text()).unwrap();
        assert_eq!(back.question().command.as_deref(), Some(long.as_str()));
    }

    proptest! {
        #[test]
        fn any_command_and_fact_survive(command in "(?s).*", fact in "(?s).*") {
            let mut q = run(&command);
            q.facts[0].text = fact;
            let r = Request::new(q, [3; 16], 5).unwrap();
            prop_assert_eq!(Request::parse(r.text()).unwrap(), r);
        }

        #[test]
        fn one_changed_byte_changes_the_hash(at in 0usize..200, bit in 0u8..7) {
            let r = Request::new(run("a"), [7; 16], 99).unwrap();
            let mut bytes = r.text().as_bytes().to_vec();
            let i = at % bytes.len();
            bytes[i] ^= 1 << bit;
            prop_assert_ne!(<[u8; 32]>::from(Sha256::digest(&bytes)), r.hash());
        }
    }
}
