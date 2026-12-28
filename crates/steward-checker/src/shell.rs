//! Walks a command for [`crate::plan`]: it keeps the state that decides which file a relative path means (the folder and
//! literal variables), and hands each simple command to a policy.
//!
//! `brush-parser` reads the shell text (D102). It was picked on 2026-12-20 over `yash-syntax` (GPL), `tree-sitter-bash`
//! (C code beside open secrets) and our own reader, which took `[` for a file pattern. Ours is only what a command
//! changes for the ones after it. Text it cannot read counts as not read. brush reads bash: what only zsh runs is caught
//! here by hand where we know it (its precommand words, a bare `(`), and the rest is a known gap (threat model).
//!
//! What may or may not have run leaves what it changed unknown: a branch, a loop, what follows `&&` or `||` once its
//! list ends. A command in a pipeline or before a single `&` runs in a shell of its own.

use std::{collections::BTreeMap, io::Cursor};

use brush_parser::{
    Parser, ParserOptions,
    ast::{
        AndOr, AndOrList, Assignment, AssignmentName, AssignmentValue, Command,
        CommandPrefixOrSuffixItem, CompoundCommand, CompoundList, ExtendedTestExpr,
        IoFileRedirectKind, IoFileRedirectTarget, IoRedirect, Pipeline, RedirectList,
        SeparatorOperator, SimpleCommand,
    },
    word::{self, Parameter, ParameterExpr, TildeExpr, WordPiece, WordPieceWithSource},
};

/// Stands for a part of a word that cannot be known before the command runs.
pub const U: char = '\0';

/// How many characters are read and built in all: text inside text counts again each time, and so does a variable each
/// time it is used.
const READ_MAX: usize = 2_000_000;
/// Text inside text (`$(...)`, `bash -c`) is read this deep.
const DEPTH_MAX: usize = 48;

/// Which programs read or write which files.
pub trait Policy {
    /// A simple command without its assignments and wrappers (never empty).
    fn command(&mut self, words: &[String], shell: &mut Shell, pipes: bool, in_subst: bool);
    /// A file read as code (`< X`, a `\i X` line).
    fn read(&mut self, word: &str, shell: &Shell);
    /// A file the command writes (`> X`).
    fn write(&mut self, word: &str, shell: &Shell);
}

/// What one command can change for the next.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct State {
    cwd: Option<String>,
    vars: BTreeMap<String, String>,
}

impl State {
    /// Forgets what is not the same in `other`.
    fn keep_common(&mut self, other: &Self) {
        if self.cwd != other.cwd {
            self.cwd = None;
        }
        self.vars.retain(|k, v| other.vars.get(k) == Some(v));
    }
}

#[derive(Debug, Default)]
pub struct Shell {
    /// Empty: not known, also once the command sets it.
    home: String,
    /// With `CDPATH`, `cd sub` can go to another folder than the one below this one.
    has_cdpath: bool,
    state: State,
    depth: usize,
    read: usize,
    /// A part of the text could not be read, or it went past a limit: what was found is not all there is.
    pub gave_up: bool,
}

pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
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

/// `NAME=value`.
fn assignment(word: &str) -> Option<(&str, &str)> {
    word.split_once('=').filter(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The files named by `\i` and `\ir` lines of psql.
pub fn meta_includes(text: &str, shell: &Shell, policy: &mut dyn Policy) {
    for part in text.split(['\n', ';']) {
        let Some(rest) = part.trim_start_matches([' ', '\t']).strip_prefix("\\i") else {
            continue;
        };
        let rest = rest.strip_prefix('r').unwrap_or(rest);
        if let Some(file) = rest
            .split_whitespace()
            .next()
            .filter(|_| rest.starts_with([' ', '\t']))
        {
            policy.read(file.trim_matches(['\'', '"']), shell);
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
/// dlx, uv run, the precommand words of zsh (`builtin`, `noglob`, `nocorrect`, `-`, `repeat <n>`), and leading
/// assignments.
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
            "builtin" | "noglob" | "nocorrect" | "-" => rest,
            "repeat" if !next.is_empty() && next.chars().all(|c| c.is_ascii_digit()) => &rest[1..],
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

/// The texts inside `${NAME...}` that the shell expands too, when it gets to them.
fn inside(expr: &ParameterExpr) -> Option<&str> {
    match expr {
        ParameterExpr::UseDefaultValues {
            default_value: t, ..
        }
        | ParameterExpr::AssignDefaultValues {
            default_value: t, ..
        }
        | ParameterExpr::IndicateErrorIfNullOrUnset {
            error_message: t, ..
        }
        | ParameterExpr::UseAlternativeValue {
            alternative_value: t,
            ..
        }
        | ParameterExpr::RemoveSmallestSuffixPattern { pattern: t, .. }
        | ParameterExpr::RemoveLargestSuffixPattern { pattern: t, .. }
        | ParameterExpr::RemoveSmallestPrefixPattern { pattern: t, .. }
        | ParameterExpr::RemoveLargestPrefixPattern { pattern: t, .. } => t.as_deref(),
        _ => None,
    }
}

impl Shell {
    pub fn new(home: &str, cwd: &str) -> Self {
        Self {
            home: home.to_owned(),
            state: State {
                cwd: cwd.starts_with('/').then(|| normalise(cwd)),
                vars: BTreeMap::new(),
            },
            ..Self::default()
        }
    }

    /// A new shell in another folder, as a program the command starts gets one.
    #[must_use]
    pub fn at(&self, cwd: &str) -> Self {
        Self::new(&self.home, cwd)
    }

    pub fn cwd(&self) -> Option<&str> {
        self.state.cwd.as_deref()
    }

    pub fn forget_folder(&mut self) {
        self.state.cwd = None;
    }

    pub fn forget_variables(&mut self) {
        self.state.vars.clear();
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
        self.cwd().map(|cwd| format!("{cwd}/{word}"))
    }

    /// The absolute path of a word, when all of it is known.
    pub fn absolute(&self, word: &str) -> Option<String> {
        if word.is_empty() || word.contains(U) {
            return None;
        }
        if word.starts_with('/') {
            return Some(normalise(word));
        }
        self.cwd().map(|cwd| normalise(&format!("{cwd}/{word}")))
    }

    /// `false` once the text costs too much.
    fn spend(&mut self, count: usize) -> bool {
        self.read += count + 1;
        self.gave_up |= self.read > READ_MAX;
        self.read <= READ_MAX
    }

    fn set(&mut self, name: &str, value: Option<&str>) {
        if name == "HOME" {
            self.home.clear();
        }
        self.has_cdpath |= name == "CDPATH";
        match value.filter(|v| !v.contains(U)) {
            Some(v) => self.state.vars.insert(name.to_owned(), v.to_owned()),
            None => self.state.vars.remove(name),
        };
    }

    fn set_all(&mut self, words: &[String]) {
        for (name, value) in words.iter().filter_map(|w| assignment(w)) {
            self.set(name, Some(value));
        }
    }

    fn known(&mut self, name: &str) -> String {
        let value = match self.state.vars.get(name) {
            Some(value) => value.clone(),
            None if name == "HOME" => self.home.clone(),
            None => String::new(),
        };
        let is_set = self.state.vars.contains_key(name) || !value.is_empty();
        if is_set && self.spend(value.len()) {
            value
        } else {
            U.to_string()
        }
    }

    /// Runs something in a shell of its own: what it changes is gone afterwards, what it reads and writes is not.
    fn apart(&mut self, run: impl FnOnce(&mut Self)) {
        let before = self.state.clone();
        run(self);
        self.state = before;
    }

    /// Runs something that may not run: what it changes is not known afterwards.
    fn maybe(&mut self, run: impl FnOnce(&mut Self)) {
        let before = self.state.clone();
        run(self);
        self.state.keep_common(&before);
    }

    /// A body that runs any number of times. The second time it starts with what the first one left.
    fn again(&mut self, run: impl Fn(&mut Self)) {
        let before = self.state.clone();
        self.maybe(&run);
        if self.state != before {
            self.maybe(&run);
        }
    }

    /// Reads a text as commands in a shell of its own: `$(...)`, `bash -c`.
    pub fn scan_sub(&mut self, text: &str, policy: &mut dyn Policy, in_subst: bool) {
        self.apart(|s| s.scan(text, policy, in_subst));
    }

    /// The same in a new shell, which knows none of the variables.
    pub fn scan_new(&mut self, text: &str, policy: &mut dyn Policy, in_subst: bool) {
        self.apart(|s| {
            s.forget_variables();
            s.scan(text, policy, in_subst);
        });
    }

    /// Reads a text as commands, calling the policy for each simple one.
    pub fn scan(&mut self, text: &str, policy: &mut dyn Policy, in_subst: bool) {
        if self.depth >= DEPTH_MAX {
            self.gave_up = true;
        }
        if self.gave_up || !self.spend(text.len()) {
            return;
        }
        let options = ParserOptions::default();
        let Ok(program) = Parser::new(Cursor::new(text), &options).parse_program() else {
            self.gave_up = true;
            return;
        };
        self.depth += 1;
        for list in &program.complete_commands {
            self.list(list, policy, in_subst);
        }
        self.depth -= 1;
    }

    fn list(&mut self, list: &CompoundList, policy: &mut dyn Policy, in_subst: bool) {
        for item in &list.0 {
            match item.1 {
                SeparatorOperator::Async => self.apart(|s| s.chain(&item.0, policy, in_subst)),
                SeparatorOperator::Sequence => self.chain(&item.0, policy, in_subst),
            }
        }
    }

    /// `a && b || c`. What `a` changed holds afterwards; the rest may not have run.
    fn chain(&mut self, list: &AndOrList, policy: &mut dyn Policy, in_subst: bool) {
        let start = self.state.clone();
        self.pipeline(&list.first, policy, in_subst);
        if list.additional.is_empty() {
            return;
        }
        let sure = self.state.clone();
        for next in &list.additional {
            match next {
                AndOr::And(p) => self.pipeline(p, policy, in_subst),
                // It runs when what is before it failed, and then nobody knows what that changed.
                AndOr::Or(p) => {
                    let before = self.state.clone();
                    self.state.keep_common(&start);
                    let base = self.state.clone();
                    self.pipeline(p, policy, in_subst);
                    let after = std::mem::replace(&mut self.state, before);
                    if after.cwd != base.cwd {
                        self.state.cwd = None;
                    }
                    self.state
                        .vars
                        .retain(|k, _| after.vars.get(k) == base.vars.get(k));
                }
            }
        }
        self.state.keep_common(&sure);
    }

    fn pipeline(&mut self, p: &Pipeline, policy: &mut dyn Policy, in_subst: bool) {
        let Some((last, first)) = p.seq.split_last() else {
            return;
        };
        if first.is_empty() {
            return self.command(last, policy, false, in_subst);
        }
        for c in first {
            self.apart(|s| s.command(c, policy, true, in_subst));
        }
        // bash runs the last one in a shell of its own, zsh does not.
        self.maybe(|s| s.command(last, policy, false, in_subst));
    }

    fn command(&mut self, c: &Command, policy: &mut dyn Policy, pipes: bool, in_subst: bool) {
        if !self.spend(0) {
            return;
        }
        match c {
            Command::Simple(c) => self.simple(c, policy, pipes, in_subst),
            Command::Compound(c, redirects) => {
                self.redirects(redirects.as_ref(), policy);
                self.compound(c, policy, in_subst);
            }
            // It may run later, and from another folder.
            Command::Function(f) => {
                self.redirects(f.body.1.as_ref(), policy);
                self.apart(|s| s.compound(&f.body.0, policy, in_subst));
            }
        }
    }

    fn compound(&mut self, c: &CompoundCommand, policy: &mut dyn Policy, in_subst: bool) {
        match c {
            CompoundCommand::BraceGroup(g) => self.list(&g.list, policy, in_subst),
            CompoundCommand::Subshell(g) => self.apart(|s| s.list(&g.list, policy, in_subst)),
            CompoundCommand::Coprocess(c) => {
                self.apart(|s| s.command(&c.body, policy, true, in_subst));
            }
            CompoundCommand::Arithmetic(a) => self.quoted(&a.expr.value, policy),
            CompoundCommand::ExtendedTest(t) => self.test(&t.expr, policy),
            CompoundCommand::ArithmeticForClause(f) => {
                for e in [&f.initializer, &f.condition, &f.updater]
                    .into_iter()
                    .flatten()
                {
                    self.quoted(&e.value, policy);
                }
                self.repeat(None, &f.body.list, policy, in_subst);
            }
            CompoundCommand::ForClause(f) => {
                for w in f.values.iter().flatten() {
                    self.word(&w.value, policy);
                }
                self.set(&f.variable_name, None);
                self.repeat(None, &f.body.list, policy, in_subst);
            }
            CompoundCommand::WhileClause(w) | CompoundCommand::UntilClause(w) => {
                self.repeat(Some(&w.0), &w.1.list, policy, in_subst);
            }
            CompoundCommand::CaseClause(c) => {
                self.word(&c.value.value, policy);
                let start = self.state.clone();
                let mut end = start.clone();
                for item in &c.cases {
                    self.state = start.clone();
                    for p in &item.patterns {
                        self.word(&p.value, policy);
                    }
                    if let Some(list) = &item.cmd {
                        self.list(list, policy, in_subst);
                    }
                    end.keep_common(&self.state);
                }
                self.state = end;
            }
            CompoundCommand::IfClause(i) => {
                self.list(&i.condition, policy, in_subst);
                let start = self.state.clone();
                self.list(&i.then, policy, in_subst);
                let mut end = start.clone();
                end.keep_common(&self.state);
                self.state = start;
                for e in i.elses.iter().flatten() {
                    if let Some(c) = &e.condition {
                        self.maybe(|s| s.list(c, policy, in_subst));
                    }
                    let start = self.state.clone();
                    self.list(&e.body, policy, in_subst);
                    end.keep_common(&self.state);
                    self.state = start;
                }
                self.state.keep_common(&end);
            }
        }
    }

    fn repeat(
        &mut self,
        condition: Option<&CompoundList>,
        body: &CompoundList,
        policy: &mut dyn Policy,
        in_subst: bool,
    ) {
        // The policy is borrowed for writing, so a `Fn` cannot hold it as it is.
        let policy = std::cell::RefCell::new(policy);
        self.again(|s| {
            let mut policy = policy.borrow_mut();
            if let Some(c) = condition {
                s.list(c, &mut **policy, in_subst);
            }
            s.list(body, &mut **policy, in_subst);
        });
    }

    fn test(&mut self, t: &ExtendedTestExpr, policy: &mut dyn Policy) {
        match t {
            ExtendedTestExpr::And(a, b) | ExtendedTestExpr::Or(a, b) => {
                self.test(a, policy);
                self.test(b, policy);
            }
            ExtendedTestExpr::Not(a) | ExtendedTestExpr::Parenthesized(a) => self.test(a, policy),
            ExtendedTestExpr::UnaryTest(_, a) => {
                self.word(&a.value, policy);
            }
            ExtendedTestExpr::BinaryTest(_, a, b) => {
                self.word(&a.value, policy);
                self.word(&b.value, policy);
            }
        }
    }

    fn redirects(&mut self, list: Option<&RedirectList>, policy: &mut dyn Policy) {
        for r in list.into_iter().flat_map(|l| &l.0) {
            self.redirect(r, policy);
        }
    }

    fn redirect(&mut self, r: &IoRedirect, policy: &mut dyn Policy) {
        match r {
            IoRedirect::File(_, kind, IoFileRedirectTarget::Filename(w)) => {
                let file = self.word(&w.value, policy);
                match kind {
                    IoFileRedirectKind::Read => policy.read(&file, self),
                    IoFileRedirectKind::ReadAndWrite => {
                        policy.read(&file, self);
                        policy.write(&file, self);
                    }
                    IoFileRedirectKind::Write
                    | IoFileRedirectKind::Append
                    | IoFileRedirectKind::Clobber => policy.write(&file, self),
                    IoFileRedirectKind::DuplicateInput | IoFileRedirectKind::DuplicateOutput => {}
                }
            }
            IoRedirect::File(_, _, IoFileRedirectTarget::ProcessSubstitution(_, c)) => {
                self.apart(|s| s.list(&c.list, policy, false));
            }
            IoRedirect::File(_, _, IoFileRedirectTarget::Fd(_)) => {}
            IoRedirect::File(_, _, IoFileRedirectTarget::Duplicate(w))
            | IoRedirect::HereString(_, w) => {
                self.word(&w.value, policy);
            }
            IoRedirect::OutputAndError(w, _) => {
                let file = self.word(&w.value, policy);
                policy.write(&file, self);
            }
            // Its text is data. Only `\i` lines count, and the `$(...)` that the shell expands in it.
            IoRedirect::HereDocument(_, d) => {
                for line in d.doc.value.lines().filter(|l| !l.contains(['$', '`'])) {
                    meta_includes(line, self, policy);
                }
                if d.requires_expansion {
                    self.quoted(&d.doc.value, policy);
                }
            }
        }
    }

    fn assignment(&mut self, a: &Assignment, policy: &mut dyn Policy) -> String {
        let (AssignmentName::VariableName(name) | AssignmentName::ArrayElementName(name, _)) =
            &a.name;
        let value = match &a.value {
            AssignmentValue::Scalar(w) => self.word(&w.value, policy),
            AssignmentValue::Array(all) => {
                for (_, w) in all {
                    self.word(&w.value, policy);
                }
                U.to_string()
            }
        };
        let is_plain = !a.append && matches!(a.name, AssignmentName::VariableName(_));
        if is_plain {
            format!("{name}={value}")
        } else {
            format!("{name}={U}")
        }
    }

    fn simple(&mut self, c: &SimpleCommand, policy: &mut dyn Policy, pipes: bool, in_subst: bool) {
        let mut words = Vec::new();
        let before = c.prefix.iter().flat_map(|p| &p.0);
        let after = c.suffix.iter().flat_map(|s| &s.0);
        let mut item =
            |s: &mut Self, words: &mut Vec<String>, i: &CommandPrefixOrSuffixItem| match i {
                CommandPrefixOrSuffixItem::IoRedirect(r) => s.redirect(r, policy),
                CommandPrefixOrSuffixItem::Word(w) => words.push(s.word(&w.value, policy)),
                CommandPrefixOrSuffixItem::AssignmentWord(a, _) => {
                    words.push(s.assignment(a, policy));
                }
                CommandPrefixOrSuffixItem::ProcessSubstitution(_, c) => {
                    s.apart(|s| s.list(&c.list, policy, false));
                    words.push(U.to_string());
                }
            };
        for i in before {
            item(self, &mut words, i);
        }
        if let Some(w) = &c.word_or_name {
            item(
                self,
                &mut words,
                &CommandPrefixOrSuffixItem::Word(w.clone()),
            );
        }
        for i in after {
            item(self, &mut words, i);
        }
        self.step(&words, policy, pipes, in_subst);
    }

    /// One simple command in order, so a `cd` and an assignment hold for what follows.
    fn step(&mut self, all: &[String], policy: &mut dyn Policy, pipes: bool, in_subst: bool) {
        // Also in front of one program, which may be a shell. The words of this command are read already.
        for w in all {
            if w.starts_with("HOME=") {
                self.home.clear();
            }
            self.has_cdpath |= w.starts_with("CDPATH=");
        }
        let (words, is_wrapped) = unwrap(all);
        let Some((first, args)) = words.split_first() else {
            if !is_wrapped {
                self.set_all(all);
            }
            return;
        };
        let plain: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
        match basename(first) {
            "export" | "declare" | "local" | "readonly" | "typeset" => self.set_all(args),
            "cd" | "pushd" => {
                // `cd old new` (zsh) goes to a folder the text does not name, and bash refuses it.
                self.state.cwd = match (args.first(), plain.as_slice()) {
                    (None, _) => (!self.home.is_empty()).then(|| self.home.clone()),
                    (Some(a), [folder])
                        if a != "-" && (!self.has_cdpath || folder.starts_with(['/', '.'])) =>
                    {
                        self.absolute(folder)
                    }
                    _ => None,
                };
            }
            "popd" => self.state.cwd = None,
            "read" => {
                for name in plain {
                    self.set(name, None);
                }
            }
            _ => policy.command(words, self, pipes, in_subst),
        }
    }

    /// The text a word stands for, with [`U`] for each part that only the run knows.
    fn word(&mut self, raw: &str, policy: &mut dyn Policy) -> String {
        // `[` and `[[` test something, and a lone `{` or `}` is itself. Inside a word they are a pattern or a list.
        if matches!(raw, "[" | "[[" | "{" | "}") {
            return raw.to_owned();
        }
        if !self.spend(raw.len()) {
            return U.to_string();
        }
        let Ok(pieces) = word::parse(raw, &ParserOptions::default()) else {
            self.gave_up = true;
            return U.to_string();
        };
        self.pieces(&pieces, false, policy)
    }

    /// Text that the shell expands like what stands in double quotes: a heredoc, an arithmetic expression.
    fn quoted(&mut self, raw: &str, policy: &mut dyn Policy) {
        if !self.spend(raw.len()) {
            return;
        }
        match word::parse_heredoc(raw, &ParserOptions::default()) {
            Ok(pieces) => {
                self.pieces(&pieces, true, policy);
            }
            Err(_) => self.gave_up = true,
        }
    }

    fn pieces(
        &mut self,
        all: &[WordPieceWithSource],
        is_quoted: bool,
        policy: &mut dyn Policy,
    ) -> String {
        let mut out = String::new();
        for p in all {
            match &p.piece {
                WordPiece::Text(t) if is_quoted => out.push_str(t),
                WordPiece::Text(t) => {
                    // A bare `(` is zsh's: a glob qualifier can run code (`*(e:...:)`), and bash reads it as text.
                    self.gave_up |= t.contains('(');
                    let is_pattern = |c| matches!(c, '*' | '?' | '[' | '{');
                    out.extend(t.chars().map(|c| if is_pattern(c) { U } else { c }));
                }
                WordPiece::SingleQuotedText(t) => out.push_str(t),
                WordPiece::EscapeSequence(t) => {
                    let t = t.strip_prefix('\\').unwrap_or(t);
                    out.push_str(t.strip_prefix('\n').unwrap_or(t));
                }
                WordPiece::DoubleQuotedSequence(inner)
                | WordPiece::GettextDoubleQuotedSequence(inner) => {
                    out.push_str(&self.pieces(inner, true, policy));
                }
                WordPiece::TildeExpansion(TildeExpr::Home) if !self.home.is_empty() => {
                    out.push_str(&self.home);
                }
                WordPiece::ParameterExpansion(ParameterExpr::Parameter {
                    parameter: Parameter::Named(name),
                    indirect: false,
                }) => out.push_str(&self.known(name)),
                WordPiece::ParameterExpansion(e) => {
                    if let Some(t) = inside(e) {
                        self.word(t, policy);
                    }
                    if let ParameterExpr::AssignDefaultValues {
                        parameter: Parameter::Named(name),
                        ..
                    } = e
                    {
                        self.set(name, None);
                    }
                    out.push(U);
                }
                WordPiece::CommandSubstitution(t) | WordPiece::BackquotedCommandSubstitution(t) => {
                    self.scan_sub(t, policy, true);
                    out.push(U);
                }
                WordPiece::ArithmeticExpression(e) => {
                    self.quoted(&e.value, policy);
                    out.push(U);
                }
                WordPiece::AnsiCQuotedText(_) | WordPiece::TildeExpansion(_) => out.push(U),
            }
        }
        if self.spend(out.len()) {
            out
        } else {
            U.to_string()
        }
    }
}
