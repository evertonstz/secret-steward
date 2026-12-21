//! A plain call: one program with its arguments and nothing else (D62). It runs without a shell.
//!
//! Ours (D102): `shell-words` and `shlex` only split words and take `psql; env` or `psql $(env)` as plain ones, so every
//! refusal here would stay. `brush-parser` agrees on 55 of 63 of our cases but is too big for the program that holds open
//! values (tried 2026-12-21).

/// A piece of an argument: text as it is, or the value of a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Secret(String),
}

pub type Word = Vec<Part>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainCall {
    /// `NAME=value` in front of the program, set only for it.
    pub env: Vec<(String, Word)>,
    pub program: String,
    pub args: Vec<Word>,
}

/// Why a command is not a plain call, as the end of "The command ...".
pub type NotPlain = &'static str;

const EXPANDS: NotPlain = "uses a shell expansion other than the secret's own name";
const COMBINED: NotPlain = "is more than one plain program call";

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Reader<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    secrets: &'a [String],
}

impl Reader<'_> {
    /// After a `$`. Only `$NAME` and `${NAME}` of a known secret are allowed.
    fn dollar(&mut self, word: &mut Word) -> Result<(), NotPlain> {
        let braced = self.chars.next_if_eq(&'{').is_some();
        let mut name = String::new();
        while let Some(c) = self.chars.next_if(|c| is_name(*c)) {
            name.push(c);
        }
        if braced && self.chars.next() != Some('}') {
            return Err(EXPANDS);
        }
        if !self.secrets.contains(&name) {
            return Err(EXPANDS);
        }
        word.push(Part::Secret(name));
        Ok(())
    }

    fn double_quoted(&mut self, word: &mut Word) -> Result<(), NotPlain> {
        text(word, "");
        loop {
            match self.chars.next().ok_or("has an open quote")? {
                '"' => return Ok(()),
                '`' => return Err(EXPANDS),
                '$' => self.dollar(word)?,
                '\\' => match self.chars.next().ok_or("ends in a backslash")? {
                    '\n' => {}
                    c @ ('"' | '\\' | '$' | '`') => text(word, &c.to_string()),
                    c => text(word, &format!("\\{c}")),
                },
                c => text(word, &c.to_string()),
            }
        }
    }

    /// The next word, or `None` at the end. An empty quoted word is a word.
    fn word(&mut self) -> Result<Option<Word>, NotPlain> {
        loop {
            if self.chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {
                continue;
            }
            // A backslash at the end of a line joins it to the next.
            let mut ahead = self.chars.clone();
            if ahead.next() == Some('\\') && ahead.next() == Some('\n') {
                self.chars = ahead;
                continue;
            }
            break;
        }
        if self.chars.peek().is_none() {
            return Ok(None);
        }
        let mut word = Word::new();
        let mut first = true;
        while let Some(c) = self.chars.next_if(|c| !matches!(c, ' ' | '\t')) {
            match c {
                '\'' => {
                    text(&mut word, "");
                    loop {
                        match self.chars.next().ok_or("has an open quote")? {
                            '\'' => break,
                            c => text(&mut word, &c.to_string()),
                        }
                    }
                }
                '"' => self.double_quoted(&mut word)?,
                '$' => self.dollar(&mut word)?,
                '\\' => match self.chars.next().ok_or("ends in a backslash")? {
                    '\n' => {}
                    c => text(&mut word, &c.to_string()),
                },
                '`' | '*' | '?' | '[' | ']' | '{' | '}' => return Err(EXPANDS),
                ';' | '&' | '|' | '<' | '>' | '(' | ')' | '\n' | '\r' => return Err(COMBINED),
                '~' | '#' | '=' | '!' | '^' if first => return Err(EXPANDS),
                c => text(&mut word, &c.to_string()),
            }
            first = false;
        }
        Ok(Some(word))
    }
}

fn text(word: &mut Word, more: &str) {
    if let Some(Part::Text(t)) = word.last_mut() {
        t.push_str(more);
    } else {
        word.push(Part::Text(more.to_owned()));
    }
}

/// Splits `NAME=rest`, when the word starts that way.
fn assignment(word: &Word) -> Option<(String, Word)> {
    let Some(Part::Text(head)) = word.first() else {
        return None;
    };
    let (name, rest) = head.split_once('=')?;
    if !name.starts_with(is_name_start) || !name.chars().all(is_name) {
        return None;
    }
    let mut value = vec![Part::Text(rest.to_owned())];
    value.extend(word[1..].iter().cloned());
    Some((name.to_owned(), value))
}

/// Reads a command as one plain call, or says why it is not. When in doubt it is not.
pub fn parse(command: &str, secrets: &[String]) -> Result<PlainCall, NotPlain> {
    let mut reader = Reader {
        chars: command.trim().chars().peekable(),
        secrets,
    };
    let mut env = Vec::new();
    let program = loop {
        let word = reader.word()?.ok_or("is empty")?;
        if let Some(set) = assignment(&word) {
            env.push(set);
            continue;
        }
        match word.as_slice() {
            [Part::Text(p)] if !p.is_empty() => break p.clone(),
            _ => return Err("has no plain program name"),
        }
    };
    let mut args = Vec::new();
    while let Some(word) = reader.word()? {
        args.push(word);
    }
    Ok(PlainCall { env, program, args })
}

const EXACT: [&str; 11] = [
    "PATH",
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "SHELL",
    "HOME",
    "EDITOR",
    "VISUAL",
    "NODE_OPTIONS",
    "RUBYOPT",
    "PERL5LIB",
];
const PREFIX: [&str; 5] = ["DYLD_", "LD_", "PYTHON", "PERL5", "GIT_"];
const SUFFIX: [&str; 4] = ["PAGER", "RC", "_COMMAND", "_ASKPASS"];

/// Variables that make a program load or run something else. Setting one in front of a listed program would hand it the
/// secret with no mask, so a plain call may not set them. Compared in upper case: some programs read either spelling.
pub fn is_forbidden_env(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    EXACT.contains(&name.as_str())
        || PREFIX.iter().any(|p| name.starts_with(p))
        || SUFFIX.iter().any(|s| name.ends_with(s))
}

/// Whether the program of a call is on the list. A bare name matches a bare name; a path matches only the same path.
pub fn is_listed(program: &str, list: &[String]) -> bool {
    list.iter().any(|p| p == program)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "DB_URL_a1b2c3";

    fn read(command: &str) -> Result<PlainCall, NotPlain> {
        parse(command, &[DB.to_owned()])
    }
    fn t(s: &str) -> Word {
        vec![Part::Text(s.into())]
    }

    #[test]
    fn a_real_query() {
        let c = read("PGOPTIONS='-c x=1' psql \"$DB_URL_a1b2c3\" \\\n  -c \"select 'a;b' where n > 1 -- \\\"x\\\"\" -At").unwrap();
        assert_eq!(c.env, vec![("PGOPTIONS".into(), t("-c x=1"))]);
        assert_eq!(c.program, "psql");
        assert_eq!(
            c.args,
            vec![
                vec![Part::Text(String::new()), Part::Secret(DB.into())],
                t("-c"),
                t("select 'a;b' where n > 1 -- \"x\""),
                t("-At")
            ]
        );
    }

    #[test]
    fn a_secret_inside_a_word() {
        let c = read("curl -H \"Authorization: Bearer ${DB_URL_a1b2c3}\" a=b").unwrap();
        assert_eq!(
            c.args[1],
            vec![
                Part::Text("Authorization: Bearer ".into()),
                Part::Secret(DB.into())
            ]
        );
        assert_eq!(c.args[2], t("a=b"));
    }

    #[test]
    fn single_quotes_keep_the_name_as_text() {
        assert_eq!(
            read("psql '$DB_URL_a1b2c3'").unwrap().args,
            vec![t("$DB_URL_a1b2c3")]
        );
    }

    #[test]
    fn everything_else_is_refused() {
        for bad in [
            "psql $DB_URL_a1b2c3 | head",
            "psql; env",
            "psql && env",
            "psql & env",
            "psql\nenv",
            "psql > out",
            "psql < in",
            "(psql)",
            "psql $(env)",
            "psql \"$(env)\"",
            "psql `env`",
            "psql \"`env`\"",
            "psql $HOME",
            "psql \"$HOME\"",
            "psql $DB_URL_a1b2c3x",
            "psql ${DB_URL_a1b2c3:-x}",
            "psql ${!DB_URL_a1b2c3}",
            "psql $'x'",
            "psql $1",
            "psql *.sql",
            "psql a?",
            "psql {a,b}",
            "psql ~/x",
            "psql =ls",
            "psql # note",
            "psql 'open",
            "psql \"open",
            "psql \\",
            "$DB_URL_a1b2c3",
            "FOO=1",
            "",
            "''",
        ] {
            assert!(read(bad).is_err(), "{bad:?} was read as plain");
        }
    }

    #[test]
    fn variables_that_load_or_run_code_cannot_be_set_in_front() {
        for bad in [
            "DYLD_INSERT_LIBRARIES",
            "DYLD_LIBRARY_PATH",
            "LD_PRELOAD",
            "LD_LIBRARY_PATH",
            "PATH",
            "BASH_ENV",
            "ENV",
            "ZDOTDIR",
            "SHELL",
            "HOME",
            "PAGER",
            "GIT_PAGER",
            "MANPAGER",
            "EDITOR",
            "VISUAL",
            "PSQLRC",
            "MYSQLRC",
            "GIT_SSH_COMMAND",
            "PROMPT_COMMAND",
            "SSH_ASKPASS",
            "GIT_ASKPASS",
            "NODE_OPTIONS",
            "PYTHONPATH",
            "PYTHONSTARTUP",
            "PERL5OPT",
            "PERL5LIB",
            "RUBYOPT",
            "GIT_DIR",
            "GIT_CONFIG_COUNT",
            "dyld_insert_libraries",
            "Path",
        ] {
            assert!(is_forbidden_env(bad), "{bad}");
        }
        for ok in [
            "PGPASSWORD",
            "PGOPTIONS",
            "PGSSLMODE",
            "LABEL",
            "MY_TOKEN",
            "LDAP_URL",
            "PATHS",
            "SRC_DIR",
        ] {
            assert!(!is_forbidden_env(ok), "{ok}");
        }
    }

    #[test]
    fn the_list_is_exact() {
        let list = ["psql".to_owned(), "/opt/bin/x".to_owned()];
        assert!(is_listed("psql", &list));
        assert!(is_listed("/opt/bin/x", &list));
        for no in ["./psql", "/tmp/psql", "x", "psql2", "PSQL"] {
            assert!(!is_listed(no, &list), "{no}");
        }
    }
}
