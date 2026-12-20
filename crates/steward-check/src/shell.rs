//! A small shell reader for [`crate::files`]: it walks a command's text, keeps the state that decides which file a
//! relative path means (the folder and literal variables), and hands each simple command to a policy. Not a full parser:
//! it knows quotes, `$`, heredocs, redirections, separators, subshells, function bodies and the control keywords.
//!
//! A `cd` or an assignment is trusted afterwards only when it surely ran in this shell: first in its statement, or later
//! in an `&&` chain for the rest of that chain. After a list ends, what a `&&`/`||` branch, a loop or an `if`/`case` body
//! changed is unknown. A command in a pipeline or before a single `&` runs in a subshell and changes nothing.

use std::collections::{BTreeMap, BTreeSet};

/// Stands for a part of a word that cannot be known before the command runs.
pub const U: char = '\0';

/// Text inside text (`$(...)`, a subshell, a function body, `bash -c`) is read this deep. The command is untrusted, and
/// every level takes a piece of the stack.
const DEPTH_MAX: usize = 48;
/// How many characters are read and built in all: text inside text counts again each time, and so does a variable each
/// time it is used.
const READ_MAX: usize = 2_000_000;

/// What a body (a loop, an `if`, a `case`, the commands after `&&` or `||`) may have changed.
#[derive(Debug, Default, Clone)]
struct Frame {
    cd: bool,
    vars: BTreeSet<String>,
}

/// Which programs read or write which files.
pub trait Policy {
    /// A simple command without its keywords, assignments and wrappers (never empty).
    fn command(&mut self, words: &[String], shell: &mut Shell, pipes: bool, in_subst: bool);
    /// A file read as code (`< X`, a `\i X` line).
    fn read(&mut self, word: &str, shell: &Shell);
    /// A file the command writes (`> X`).
    fn write(&mut self, word: &str, shell: &Shell);
}

#[derive(Debug, Default)]
pub struct Shell {
    /// Empty: not known, also once the command sets it.
    home: String,
    /// With `CDPATH`, `cd sub` can go to another folder than the one below this one.
    has_cdpath: bool,
    pub vars: BTreeMap<String, String>,
    pub cwd: Option<String>,
    frames: Vec<Frame>,
    or_span: Option<Frame>,
    depth: usize,
    read: usize,
    /// The text went past [`DEPTH_MAX`] or [`READ_MAX`]: what was found is not all there is.
    pub gave_up: bool,
}

#[derive(Debug)]
struct Saved {
    cwd: Option<String>,
    vars: BTreeMap<String, String>,
    frames: Vec<Frame>,
    or_span: Option<Frame>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    End,
    And,
    Or,
    Pipe,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Redirect {
    No,
    Read,
    Write,
    Skip,
}

#[derive(Debug)]
struct Heredoc {
    end: String,
    is_quoted: bool,
    strips: bool,
}

pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_name(text: &str) -> bool {
    text.starts_with(is_name_start) && text.chars().all(is_name_char)
}

/// `NAME=value`.
fn assignment(word: &str) -> Option<(&str, &str)> {
    word.split_once('=').filter(|(name, _)| is_name(name))
}

/// Ends a word of the shell.
fn is_break(c: char) -> bool {
    c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')')
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t'
}

pub fn normalise(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    format!("/{}", out.join("/"))
}

fn text(src: &[char]) -> String {
    src.iter().collect()
}

fn at(src: &[char], k: usize) -> Option<char> {
    src.get(k).copied()
}

fn find(src: &[char], c: char, from: usize) -> Option<usize> {
    src.iter()
        .skip(from)
        .position(|x| *x == c)
        .map(|i| i + from)
}

fn starts_with(src: &[char], k: usize, what: &str) -> bool {
    what.chars()
        .enumerate()
        .all(|(i, c)| at(src, k + i) == Some(c))
}

fn slice(src: &[char], from: usize, to: usize) -> &[char] {
    src.get(from..to.max(from)).unwrap_or_default()
}

/// The index of the quote that closes the one at `open`. `escapes`: the quote of `$'...'`, where a backslash hides the
/// next character.
fn close_quote(src: &[char], open: usize, escapes: bool) -> Option<usize> {
    if !escapes {
        return find(src, '\'', open + 1);
    }
    let mut k = open + 1;
    while let Some(c) = at(src, k) {
        match c {
            '\\' => k += 1,
            '\'' => return Some(k),
            _ => {}
        }
        k += 1;
    }
    None
}

/// The index of the last character of the quoted part or the escape that starts at `k`; `k` itself when none does,
/// nothing when a quote never closes.
fn end_of_quoted(src: &[char], k: usize) -> Option<usize> {
    match at(src, k) {
        Some('\\') => Some(k + 1),
        Some('\'') => close_quote(src, k, false),
        Some('$') if at(src, k + 1) == Some('\'') => close_quote(src, k + 1, true),
        Some('"') => {
            let mut k = k + 1;
            while let Some(c) = at(src, k).filter(|c| *c != '"') {
                k += if c == '\\' { 2 } else { 1 };
            }
            Some(k)
        }
        _ => Some(k),
    }
}

/// The index of the character that closes the group opened at `open`, skipping quotes.
fn close_group(
    src: &[char],
    open: usize,
    (opens, closes): (char, char),
    counts: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut depth = 1;
    let mut k = open + 1;
    while let Some(c) = at(src, k) {
        let end = end_of_quoted(src, k)?;
        if end != k {
            k = end;
        } else if c == opens && counts(k) {
            depth += 1;
        } else if c == closes && counts(k) {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
        k += 1;
    }
    None
}

fn close_paren(src: &[char], open: usize) -> Option<usize> {
    close_group(src, open, ('(', ')'), |_| true)
}

/// A `{` or `}` counts only as a word of its own.
fn close_brace(src: &[char], open: usize) -> Option<usize> {
    close_group(src, open, ('{', '}'), |k| {
        (k == 0 || at(src, k - 1).is_some_and(is_break)) && at(src, k + 1).is_none_or(is_break)
    })
}

fn skip(src: &[char], mut k: usize, what: impl Fn(char) -> bool) -> usize {
    while at(src, k).is_some_and(&what) {
        k += 1;
    }
    k
}

/// The index of the `{` of a function definition that starts at `k`: `function f {`, `function f() {`, `f() {`.
fn function_body(src: &[char], k: usize) -> Option<usize> {
    let name = |k: usize| {
        at(src, k)
            .filter(|c| is_name_start(*c))
            .map(|_| skip(src, k, |c| is_name_char(c) || matches!(c, '.' | ':' | '-')))
    };
    let parens = |k: usize| {
        let k = skip(src, k, is_blank);
        (at(src, k) == Some('('))
            .then(|| skip(src, k + 1, is_blank))
            .filter(|k| at(src, *k) == Some(')'))
            .map(|k| k + 1)
    };
    let body = |k: usize| {
        let k = skip(src, k, |c| is_blank(c) || c == '\n');
        (at(src, k) == Some('{') && at(src, k + 1).is_some_and(|c| is_blank(c) || c == '\n'))
            .then_some(k)
    };
    let with_keyword = || {
        let after = k + "function".len();
        let start = skip(src, after, is_blank);
        if !starts_with(src, k, "function") || start == after {
            return None;
        }
        let end = name(start)?;
        body(parens(end).unwrap_or(end))
    };
    with_keyword().or_else(|| body(parens(name(k)?)?))
}

fn unquote(path: &str) -> &str {
    let path = path.strip_prefix(['\'', '"']).unwrap_or(path);
    path.strip_suffix(['\'', '"']).unwrap_or(path)
}

/// A `\i file` or `\ir file` of psql at `k`: the file and the index after it.
fn include_at(src: &[char], k: usize) -> Option<(String, usize)> {
    let k = skip(src, k, is_blank);
    if !starts_with(src, k, "\\i") {
        return None;
    }
    let k = k + 2 + usize::from(at(src, k + 2) == Some('r'));
    let from = skip(src, k, is_blank);
    let to = skip(src, from, |c| !c.is_whitespace());
    (from > k && to > from).then(|| (text(slice(src, from, to)), to))
}

/// The files named by `\i` and `\ir` lines of psql input (a `-c` argument).
pub fn meta_includes(word: &str, shell: &Shell, policy: &mut dyn Policy) {
    let src: Vec<char> = word.chars().collect();
    let mut k = 0;
    while k <= src.len() {
        let found = (k == 0).then(|| include_at(&src, 0)).flatten().or_else(|| {
            matches!(at(&src, k), Some('\n' | ';'))
                .then(|| include_at(&src, k + 1))
                .flatten()
        });
        if let Some((file, end)) = found {
            policy.read(unquote(&file), shell);
            k = end;
        } else {
            k += 1;
        }
    }
}

/// Drops leading flags; those in `valued` take the next word with them.
fn skip_flags<'a>(words: &'a [String], valued: &[&str]) -> &'a [String] {
    let mut k = 0;
    while let Some(w) = words.get(k).filter(|w| w.starts_with('-')) {
        if w == "--" {
            return &words[k + 1..];
        }
        k += if valued.contains(&w.as_str()) { 2 } else { 1 };
    }
    words.get(k..).unwrap_or_default()
}

/// `10`, `1.5m`: how long `timeout` waits.
fn is_duration(word: &str) -> bool {
    let number = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
    !number.is_empty() && number.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The command a wrapper runs, and whether there was one: env, time, sudo, timeout, nice, npx, bunx, pnpm/yarn exec or
/// dlx, uv run, and leading assignments.
fn unwrap(all: &[String]) -> (&[String], bool) {
    let mut words = all;
    let mut is_wrapped = false;
    while let Some(first) = words.first() {
        let next = words.get(1).map_or("", String::as_str);
        let rest = &words[1..];
        if assignment(first).is_some() {
            words = rest;
            continue;
        }
        words = match basename(first) {
            "env" | "time" | "nohup" | "exec" | "command" | "sudo" => skip_flags(
                rest,
                &[
                    "-u", "--unset", "--user", "-g", "--group", "-C", "--chdir", "-a",
                ],
            ),
            "timeout" => {
                let rest = skip_flags(rest, &["-k", "-s", "--kill-after", "--signal"]);
                match rest.split_first() {
                    Some((time, rest)) if is_duration(time) => rest,
                    _ => rest,
                }
            }
            "nice" => skip_flags(rest, &["-n", "--adjustment"]),
            "npx" | "bunx" => skip_flags(rest, &["-p", "--package"]),
            "pnpm" | "yarn" | "npm" if next == "exec" || next == "dlx" => {
                skip_flags(&rest[1..], &[])
            }
            "uv" if next == "run" => skip_flags(&rest[1..], &["--with", "-p", "--python"]),
            _ => break,
        };
        is_wrapped = true;
    }
    (words, is_wrapped)
}

impl Shell {
    pub fn new(home: &str, cwd: &str) -> Self {
        Self {
            home: home.to_owned(),
            cwd: cwd.starts_with('/').then(|| normalise(cwd)),
            ..Self::default()
        }
    }

    /// The path of a file to open, when all of it is known. A `..` stays: after a folder that is a link the system goes up
    /// from where the link leads, which no text tells.
    pub fn file(&self, word: &str) -> Option<String> {
        let path = self.absolute(word)?;
        if !word.split('/').any(|part| part == "..") {
            return Some(path);
        }
        if word.starts_with('/') {
            return Some(word.to_owned());
        }
        self.cwd.as_ref().map(|cwd| format!("{cwd}/{word}"))
    }

    /// The absolute path of a word, when all of it is known.
    pub fn absolute(&self, word: &str) -> Option<String> {
        if word.is_empty() || word.contains(U) {
            return None;
        }
        if word.starts_with('/') {
            return Some(normalise(word));
        }
        self.cwd
            .as_ref()
            .map(|cwd| normalise(&format!("{cwd}/{word}")))
    }

    // A subshell keeps its own folder and variables: what it changes is undone when it ends. Reads and writes found
    // inside still count.
    fn save(&mut self) -> Saved {
        Saved {
            cwd: self.cwd.clone(),
            vars: self.vars.clone(),
            frames: std::mem::take(&mut self.frames),
            or_span: self.or_span.take(),
        }
    }

    fn restore(&mut self, saved: Saved) {
        self.cwd = saved.cwd;
        self.vars = saved.vars;
        self.frames = saved.frames;
        self.or_span = saved.or_span;
    }

    pub fn scan_sub(&mut self, src: &[char], policy: &mut dyn Policy, in_subst: bool) {
        let saved = self.save();
        self.scan(src, policy, in_subst);
        self.restore(saved);
    }

    /// A body that ends: a folder or a variable it set may not hold afterwards.
    fn end_body(&mut self, frame: &Frame) {
        if frame.cd {
            self.cwd = None;
        }
        self.vars.retain(|name, _| !frame.vars.contains(name));
    }

    fn note(&mut self, what: impl Fn(&mut Frame)) {
        if let Some(f) = self.frames.last_mut() {
            what(f);
        }
        if let Some(f) = &mut self.or_span {
            what(f);
        }
    }

    fn note_var(&mut self, name: &str) {
        if name == "HOME" {
            self.home.clear();
        }
        self.has_cdpath |= name == "CDPATH";
        self.note(|f| {
            f.vars.insert(name.to_owned());
        });
    }

    fn forget(&mut self, name: &str) {
        self.vars.remove(name);
        self.note_var(name);
    }

    fn known(&mut self, name: &str) -> String {
        match self.vars.get(name) {
            Some(value) => {
                self.read += value.len();
                if self.read > READ_MAX {
                    self.gave_up = true;
                    return U.to_string();
                }
                value.clone()
            }
            None if name == "HOME" && !self.home.is_empty() => self.home.clone(),
            None => U.to_string(),
        }
    }

    /// `$NAME`, `${NAME}`, `$(...)` at `k`: the text it stands for and the index after it. A `$(...)` is also read as a
    /// command. `in_quotes`: inside double quotes, where `$'` starts nothing.
    fn dollar(
        &mut self,
        src: &[char],
        k: usize,
        in_quotes: bool,
        policy: &mut dyn Policy,
    ) -> (String, usize) {
        let unknown = U.to_string();
        match at(src, k + 1) {
            Some('(') => {
                let end = close_paren(src, k + 1).unwrap_or(src.len());
                if at(src, k + 2) != Some('(') {
                    self.scan_sub(slice(src, k + 2, end), policy, true);
                }
                (unknown, end + 1)
            }
            Some('{') => {
                let end = find(src, '}', k).unwrap_or(src.len());
                let name = text(slice(src, k + 2, end));
                let value = if is_name(&name) {
                    self.known(&name)
                } else {
                    unknown
                };
                (value, end + 1)
            }
            Some('\'') if !in_quotes => {
                let end = close_quote(src, k + 1, true).map_or(src.len(), |c| c + 1);
                (unknown, end)
            }
            Some(c) if is_name_start(c) => {
                let end = skip(src, k + 1, is_name_char);
                (self.known(&text(slice(src, k + 1, end))), end)
            }
            // `$1`, `$@`, `$?` and the like; before anything else a `$` is only a `$`.
            Some(c) if c.is_ascii_digit() || "@*#?$!-".contains(c) => (unknown, k + 2),
            _ => ("$".to_owned(), k + 1),
        }
    }

    /// A heredoc body is data. Only `\i` lines count, and in an unquoted body the `$(...)` it expands.
    fn heredoc_body(&mut self, body: &[char], is_quoted: bool, policy: &mut dyn Policy) {
        for line in body.split(|c| *c == '\n') {
            if let Some((file, _)) = include_at(line, 0)
                && !file.contains(['$', '`'])
            {
                policy.read(unquote(&file), self);
            }
        }
        let mut k = 0;
        while !is_quoted && k < body.len() {
            if !starts_with(body, k, "$(") {
                k += 1;
                continue;
            }
            let Some(close) = close_paren(body, k + 1) else {
                self.scan_sub(slice(body, k + 2, body.len()), policy, true);
                break;
            };
            self.scan_sub(slice(body, k + 2, close), policy, true);
            k = close + 1;
        }
    }

    fn set_vars(&mut self, words: &[String]) {
        for (name, value) in words.iter().filter_map(|w| assignment(w)) {
            self.note_var(name);
            if value.contains(U) {
                self.vars.remove(name);
            } else {
                self.vars.insert(name.to_owned(), value.to_owned());
            }
        }
    }

    /// Control words open and close bodies, or are only keywords before the command. The rest, or nothing when nothing is
    /// left to run.
    fn control<'a>(&mut self, all: &'a [String]) -> Option<&'a [String]> {
        let mut words = all;
        while let Some(first) = words.first() {
            match first.as_str() {
                "if" | "while" | "until" | "case" => self.frames.push(Frame::default()),
                "for" | "select" => {
                    self.frames.push(Frame::default());
                    if let Some(name) = words.get(1) {
                        self.forget(name);
                    }
                    return None;
                }
                // The earlier branch may or may not have run: what it changed is unknown here.
                "elif" | "else" => {
                    if let Some(f) = self.frames.last().cloned() {
                        self.end_body(&f);
                    }
                }
                "fi" | "done" | "esac" => {
                    if let Some(f) = self.frames.pop() {
                        self.end_body(&f);
                    }
                }
                "then" | "do" | "!" | "{" | "}" => {}
                _ => return Some(words),
            }
            words = &words[1..];
        }
        None
    }

    /// One simple command in order, so a `cd` and an assignment hold for what follows. `no_effect`: it runs in a subshell
    /// (a pipeline, before `&`).
    fn step(
        &mut self,
        all: &[String],
        pipes: bool,
        policy: &mut dyn Policy,
        in_subst: bool,
        no_effect: bool,
    ) {
        // Also in front of one program, which may be a shell. The words of this command are read already.
        for w in all {
            if w.starts_with("HOME=") {
                self.home.clear();
            }
            self.has_cdpath |= w.starts_with("CDPATH=");
        }
        let Some(kept) = self.control(all) else {
            return;
        };
        let (words, is_wrapped) = unwrap(kept);
        let Some((first, args)) = words.split_first() else {
            if !is_wrapped && !no_effect {
                self.set_vars(kept);
            }
            return;
        };
        let plain: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
        match basename(first) {
            "export" | "declare" | "local" | "readonly" | "typeset" => {
                if !no_effect {
                    self.set_vars(args);
                }
            }
            "cd" | "pushd" => {
                if no_effect {
                    return;
                }
                // `cd old new` (zsh) goes to a folder the text does not name, and bash refuses it.
                self.cwd = match (args.first(), plain.as_slice()) {
                    (None, _) => (!self.home.is_empty()).then(|| self.home.clone()),
                    (Some(a), [folder])
                        if a != "-" && (!self.has_cdpath || folder.starts_with(['/', '.'])) =>
                    {
                        self.absolute(folder)
                    }
                    _ => None,
                };
                self.note(|f| f.cd = true);
            }
            "popd" => {
                if !no_effect {
                    self.cwd = None;
                }
            }
            "read" => {
                for name in plain {
                    self.forget(name);
                }
            }
            _ => policy.command(words, self, pipes, in_subst),
        }
    }

    /// Reads `src` as shell text, calling the policy for each simple command.
    pub fn scan(&mut self, src: &[char], policy: &mut dyn Policy, in_subst: bool) {
        self.read += src.len();
        if self.depth >= DEPTH_MAX || self.read > READ_MAX {
            self.gave_up = true;
            return;
        }
        self.depth += 1;
        Scan {
            src,
            i: 0,
            word: None,
            words: Vec::new(),
            redirect: Redirect::No,
            after_pipe: false,
            heredocs: Vec::new(),
            subshells: Vec::new(),
            in_subst,
            shell: self,
            policy,
        }
        .all();
        self.depth -= 1;
    }
}

/// One text being read.
struct Scan<'a> {
    src: &'a [char],
    i: usize,
    word: Option<String>,
    words: Vec<String>,
    redirect: Redirect,
    after_pipe: bool,
    heredocs: Vec<Heredoc>,
    subshells: Vec<Saved>,
    in_subst: bool,
    shell: &'a mut Shell,
    policy: &'a mut dyn Policy,
}

impl Scan<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        at(self.src, self.i + ahead)
    }

    fn push(&mut self, text: &str) {
        self.word.get_or_insert_default().push_str(text);
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        match self.redirect {
            Redirect::Read => self.policy.read(&word, self.shell),
            Redirect::Write => self.policy.write(&word, self.shell),
            Redirect::No => self.words.push(word),
            Redirect::Skip => {}
        }
        self.redirect = Redirect::No;
    }

    fn end_command(&mut self, sep: Sep) {
        self.end_word();
        self.redirect = Redirect::No;
        let words = std::mem::take(&mut self.words);
        let no_effect = self.after_pipe || matches!(sep, Sep::Pipe | Sep::Background);
        self.after_pipe = sep == Sep::Pipe;
        if !words.is_empty() {
            self.shell.step(
                &words,
                sep == Sep::Pipe,
                self.policy,
                self.in_subst,
                no_effect,
            );
        }
        // What follows `&&` or `||` may not run: a cd or an assignment there is unknown once the list ends.
        if matches!(sep, Sep::And | Sep::Or) {
            self.shell.or_span.get_or_insert_default();
        }
    }

    fn end_list(&mut self, sep: Sep) {
        self.end_command(sep);
        if let Some(f) = self.shell.or_span.take() {
            self.shell.end_body(&f);
        }
    }

    /// The number before a redirection (`2>`) is a file descriptor, not an argument.
    fn drop_descriptor(&mut self) {
        if self
            .word
            .as_ref()
            .is_some_and(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()))
        {
            self.word = None;
        } else {
            self.end_word();
        }
    }

    fn all(mut self) {
        while let Some(c) = self.peek(0) {
            self.next(c);
        }
        self.end_list(Sep::End);
        while let Some(saved) = self.subshells.pop() {
            self.shell.restore(saved);
        }
    }

    fn next(&mut self, c: char) {
        // A function definition: its body has its own state, restored afterwards. Reads and writes inside still count.
        if self.word.is_none()
            && self.words.is_empty()
            && self.redirect == Redirect::No
            && c.is_ascii_alphabetic()
            && let Some(open) = function_body(self.src, self.i)
        {
            let close = close_brace(self.src, open).unwrap_or(self.src.len());
            self.shell
                .scan_sub(slice(self.src, open + 1, close), self.policy, self.in_subst);
            self.i = close + 1;
            return;
        }
        match c {
            ' ' | '\t' => {
                self.end_word();
                self.i += 1;
            }
            '\n' => {
                self.end_list(Sep::End);
                self.i += 1;
                self.heredoc_bodies();
            }
            ';' => {
                self.end_list(Sep::End);
                self.i += 1;
            }
            '&' => self.ampersand(),
            '|' => {
                let is_or = self.peek(1) == Some('|');
                self.end_command(if is_or { Sep::Or } else { Sep::Pipe });
                self.i += if is_or || self.peek(1) == Some('&') {
                    2
                } else {
                    1
                };
            }
            '(' => {
                self.end_command(Sep::End);
                let saved = self.shell.save();
                self.subshells.push(saved);
                self.i += 1;
            }
            ')' => {
                self.end_list(Sep::End);
                if let Some(saved) = self.subshells.pop() {
                    self.shell.restore(saved);
                }
                self.i += 1;
            }
            '>' => {
                self.drop_descriptor();
                let next = self.peek(1);
                self.redirect = if next == Some('&') {
                    Redirect::Skip
                } else {
                    Redirect::Write
                };
                self.i += if matches!(next, Some('&' | '>' | '|')) {
                    2
                } else {
                    1
                };
            }
            '<' => self.less(),
            '#' if self.word.is_none() => self.i = skip(self.src, self.i, |c| c != '\n'),
            '\'' => {
                let close = find(self.src, '\'', self.i + 1).unwrap_or(self.src.len());
                self.push(&text(slice(self.src, self.i + 1, close)));
                self.i = close + 1;
            }
            '"' => self.double_quoted(),
            '\\' => {
                let next = self.peek(1).filter(|c| *c != '\n');
                self.push(&next.map(String::from).unwrap_or_default());
                self.i += 2;
            }
            '$' => {
                // The word starts before what is read inside the `$(...)`.
                self.push("");
                let (text, next) = self.shell.dollar(self.src, self.i, false, self.policy);
                self.push(&text);
                self.i = next;
            }
            '`' => {
                self.push("");
                self.i = self.backticks(self.i);
            }
            '~' if self.word.is_none()
                && self
                    .peek(1)
                    .is_none_or(|c| is_break(c) || matches!(c, '/' | '<' | '>')) =>
            {
                let home = if self.shell.home.is_empty() {
                    U.to_string()
                } else {
                    self.shell.home.clone()
                };
                self.push(&home);
                self.i += 1;
            }
            _ => {
                // A lone `{` is the group keyword; a `{` inside a word is a brace list.
                let is_group = self.word.is_none() && self.peek(1).is_none_or(char::is_whitespace);
                let is_unknown = matches!(c, '*' | '?' | '[') || (c == '{' && !is_group);
                self.word
                    .get_or_insert_default()
                    .push(if is_unknown { U } else { c });
                self.i += 1;
            }
        }
    }

    fn ampersand(&mut self) {
        match self.peek(1) {
            Some('>') => {
                self.end_word();
                self.redirect = Redirect::Write;
                self.i += if self.peek(2) == Some('>') { 3 } else { 2 };
            }
            Some('&') => {
                self.end_command(Sep::And);
                self.i += 2;
            }
            // A command before a single `&` runs in the background, in a subshell; a new statement starts.
            _ => {
                self.end_list(Sep::Background);
                self.i += 1;
            }
        }
    }

    fn less(&mut self) {
        if starts_with(self.src, self.i, "<<<") {
            self.drop_descriptor();
            self.redirect = Redirect::Skip;
            self.i += 3;
        } else if starts_with(self.src, self.i, "<<") {
            self.drop_descriptor();
            self.i += 2;
            let strips = self.peek(0) == Some('-');
            self.i = skip(self.src, self.i + usize::from(strips), is_blank);
            let end = match self.peek(0) {
                Some(q @ ('\'' | '"')) => {
                    find(self.src, q, self.i + 1).map_or(self.src.len(), |c| c + 1)
                }
                _ => skip(self.src, self.i, |c| !is_break(c) && c != '<' && c != '>'),
            };
            let raw = text(slice(self.src, self.i, end));
            self.i = end;
            self.heredocs.push(Heredoc {
                end: raw.replace(['\\', '\'', '"'], ""),
                is_quoted: raw.contains(['\\', '\'', '"']),
                strips,
            });
        } else if self.peek(1) == Some('(') {
            let end = close_paren(self.src, self.i + 1).unwrap_or(self.src.len());
            self.shell
                .scan_sub(slice(self.src, self.i + 2, end), self.policy, false);
            self.push("\0");
            self.i = end + 1;
        } else {
            self.drop_descriptor();
            self.redirect = Redirect::Read;
            self.i += 1;
        }
    }

    fn heredoc_bodies(&mut self) {
        for h in std::mem::take(&mut self.heredocs) {
            let mut body: Vec<&[char]> = Vec::new();
            while self.i <= self.src.len() {
                let end = find(self.src, '\n', self.i);
                let line = slice(self.src, self.i, end.unwrap_or(self.src.len()));
                self.i = end.unwrap_or(self.src.len()) + 1;
                let from = if h.strips {
                    skip(line, 0, |c| c == '\t')
                } else {
                    0
                };
                if text(&line[from..]) == h.end {
                    break;
                }
                body.push(line);
                if end.is_none() {
                    break;
                }
            }
            self.shell
                .heredoc_body(&body.join(&'\n'), h.is_quoted, self.policy);
        }
    }

    /// Reads what is between the backtick at `k` and the next one, and returns the index after that.
    fn backticks(&mut self, k: usize) -> usize {
        let end = find(self.src, '`', k + 1).unwrap_or(self.src.len());
        self.shell
            .scan_sub(slice(self.src, k + 1, end), self.policy, true);
        self.push("\0");
        end + 1
    }

    fn double_quoted(&mut self) {
        self.push("");
        let mut k = self.i + 1;
        while let Some(c) = at(self.src, k).filter(|c| *c != '"') {
            match (c, at(self.src, k + 1)) {
                ('\\', Some(next)) => {
                    match next {
                        '$' | '`' | '"' | '\\' => self.push(&next.to_string()),
                        '\n' => {}
                        _ => self.push(&format!("\\{next}")),
                    }
                    k += 2;
                }
                ('$', _) => {
                    let (text, next) = self.shell.dollar(self.src, k, true, self.policy);
                    self.push(&text);
                    k = next;
                }
                ('`', _) => k = self.backticks(k),
                _ => {
                    self.push(&c.to_string());
                    k += 1;
                }
            }
        }
        self.i = k + 1;
    }
}
