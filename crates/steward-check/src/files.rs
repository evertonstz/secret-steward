//! Which local files a command runs or reads as code, so that the checkers can read them with the command.
//!
//! Conservative: a path counts only when it is fully known from the command's own text. Anything built at run time (an
//! unknown variable, a glob, a backtick, a brace list) is skipped. Only files with a source ending are ever opened: never
//! `.env`, `.json`, a key or a file without an ending, which may be a key (D74).

use std::collections::BTreeMap;

use crate::{
    case::File,
    shell::{Policy, Shell, U, basename, meta_includes, normalise},
};

pub const FILE_MAX: usize = 16_000;
pub const FILES_MAX: usize = 4;
/// At most this many listed-but-not-shown entries go to a checker.
pub const NOT_SHOWN_MAX: usize = 8;
/// A command longer than this is not read at all: its length is the model's to choose.
pub const COMMAND_MAX: usize = 20_000;
/// A file over this many bytes is not read.
pub const FILE_BYTES_MAX: u64 = 1_000_000;
/// How many levels of `eval '...'` and `bash -c '...'` inside each other are read.
const CODE_DEPTH_MAX: usize = 4;

pub const NOT_SHOWN: &str = "[not shown]";
pub const NOT_SHOWN_STALE: &str = "[not shown: the command changes this file before using it; judge what the command writes to it]";
/// Stands for the files that the reader saw the command run or read as code without being able to tell which. It does not
/// see every one: not a program without a source ending run by its path, nor what `xargs` or `find -exec` start.
pub const UNRESOLVED: &str =
    "a script this command runs (which file it is could not be read from the command)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// One of the first [`FILES_MAX`].
    Read,
    Over,
    /// The command changes it first: what is on disk is not what runs.
    Stale,
    /// At most one, and it comes first.
    Unresolved,
    /// A program or script whose name has no source ending. It is never opened, and it is for the person and for Claude
    /// only: the checkers' entries stay the ones that were measured.
    Unnamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub path: String,
    pub usage: Use,
}

/// A script of the command that no check read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub name: String,
    pub why: String,
}

/// True when a path (a link's target, say) ends in a source ending the checkers may read.
pub fn is_source_path(path: &str) -> bool {
    const ENDINGS: [&str; 14] = [
        "sql", "sh", "bash", "zsh", "py", "js", "mjs", "cjs", "ts", "mts", "cts", "rb", "pl", "jq",
    ];
    path.rsplit_once('.')
        .is_some_and(|(_, end)| ENDINGS.contains(&end.to_ascii_lowercase().as_str()))
}

fn is_shell(program: &str) -> bool {
    matches!(program, "bash" | "sh" | "zsh")
}

fn is_interpreter(program: &str) -> bool {
    is_shell(program)
        || matches!(
            program,
            "node" | "tsx" | "ts-node" | "bun" | "deno" | "ruby" | "perl"
        )
        || program
            .strip_prefix("python")
            .is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// The letters of a word of short flags: `abc` of `-abc=1`. Empty for anything else.
fn letters(word: &str) -> &str {
    let rest = word.strip_prefix('-').unwrap_or_default();
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    &rest[..end]
}

/// A word that is only short flags, the last of them one of `ends`.
fn ends_in_flag(word: &str, ends: &[char]) -> bool {
    let l = letters(word);
    l.len() + 1 == word.len() && l.ends_with(ends)
}

/// Inline code or a module name instead of a script: `bash -c`, `python -m`, `node -e`. `bash -e` is errexit, not code.
fn is_inline(word: &str, is_shell: bool) -> bool {
    if is_shell {
        return ends_in_flag(word, &['c']);
    }
    ends_in_flag(word, &['c', 'e', 'm', 'E', 'p'])
        || matches!(word, "--eval" | "--print" | "--command")
}

/// Programs whose `-f` / `--file` is not a script to run (a force flag, a follow flag, a tar or compose file).
const NOT_A_SCRIPT_FLAG: [&str; 12] = [
    "rm", "cp", "mv", "ln", "tail", "git", "cut", "tar", "curl", "docker", "kubectl", "grep",
];
const GIT_REWRITES: [&str; 12] = [
    "checkout",
    "restore",
    "pull",
    "apply",
    "stash",
    "reset",
    "merge",
    "rebase",
    "switch",
    "cherry-pick",
    "revert",
    "am",
];
/// Folders of installed programs: those are no scripts of a project.
const INSTALLED: [&str; 9] = [
    "/bin/",
    "/sbin/",
    "/usr/",
    "/opt/homebrew/",
    "/opt/local/",
    "/nix/",
    "/System/",
    "/Library/",
    "/Applications/",
];

/// A cut file ends with a line that says how much is not shown.
pub fn cut_file(text: &str) -> String {
    let count = text.chars().count();
    if count <= FILE_MAX {
        return text.to_owned();
    }
    let shown: String = text.chars().take(FILE_MAX).collect();
    format!("{shown}\n[{} characters not shown]", count - FILE_MAX)
}

fn is_under(path: &str, folders: &[String]) -> bool {
    folders.iter().any(|d| {
        path == d
            || d == "/"
            || path
                .strip_prefix(d.as_str())
                .is_some_and(|r| r.starts_with('/'))
    })
}

#[derive(Debug, Default)]
struct Facts {
    /// A path, and whether a folder it is in changed before.
    refs: Vec<(String, bool)>,
    writes: Vec<String>,
    dirty: Vec<String>,
    /// The checkers are told that something is missing.
    is_unresolved: bool,
    /// The paths that are not opened, empty for one the command does not say.
    unnamed: Vec<String>,
    depth: usize,
}

/// The value of the first of `flags`.
fn value_of<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a str> {
    for (i, a) in args.iter().enumerate() {
        if flags.contains(&a.as_str()) {
            return args.get(i + 1).map(String::as_str);
        }
        let long = flags.iter().filter(|f| f.starts_with("--"));
        for f in long {
            if let Some(value) = a.strip_prefix(f).and_then(|r| r.strip_prefix('=')) {
                return Some(value);
            }
        }
    }
    None
}

/// Whether a command in this text starts with a part that is only known at run time: it may be any command.
fn starts_unknown(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).filter(|k| chars[*k] == U).any(|k| {
        for c in chars[..k].iter().rev() {
            if matches!(c, ';' | '&' | '|' | '\n' | '(') {
                return true;
            }
            if !c.is_whitespace() {
                return false;
            }
        }
        true
    })
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| words.contains(&w))
}

impl Facts {
    fn unnamed(&mut self, path: String) {
        if !self.unnamed.contains(&path) {
            self.unnamed.push(path);
        }
    }

    /// Something that surely runs is not shown to the checkers.
    fn missing(&mut self, path: String) {
        self.is_unresolved = true;
        self.unnamed(path);
    }

    /// Every file under a folder may be different from here on (git checkout, tar x, unzip, wget).
    fn dirty(&mut self, folder: Option<String>) {
        self.dirty.extend(folder);
    }

    /// A file that surely runs: one that cannot be shown must at least be named as missing.
    fn script(&mut self, word: &str, shell: &Shell) {
        if shell.absolute(word).is_some_and(|p| is_source_path(&p)) {
            self.read(word, shell);
        } else {
            self.missing(known(word, shell));
        }
    }

    /// Code in a word: `bash -c '...'`, `eval '...'`. It is read like the command itself.
    fn code(&mut self, text: &str, shell: &mut Shell, in_subst: bool) {
        if self.depth >= CODE_DEPTH_MAX || starts_unknown(text) {
            self.missing(String::new());
        }
        if self.depth >= CODE_DEPTH_MAX {
            return;
        }
        self.depth += 1;
        shell.scan_sub(&text.chars().collect::<Vec<_>>(), self, in_subst);
        self.depth -= 1;
    }

    fn interpreter(&mut self, program: &str, args: &[String], shell: &mut Shell, in_subst: bool) {
        let is_shell = is_shell(program);
        let manages = matches!(program, "deno" | "bun");
        let rest = match args.split_first() {
            Some((first, rest)) if manages && first == "run" => rest,
            _ => args,
        };
        for (i, w) in rest.iter().enumerate() {
            let next = rest.get(i + 1);
            if !w.starts_with('-') {
                // `bun install`, `deno task x`: a word of its own, not a file.
                if manages && !w.contains('/') && !is_source_path(w) {
                    return;
                }
                self.script(w, shell);
                // After a flag this may have been the flag's value (`node -r ./a.js x.js`), and the next word the script.
                if let Some(next) = next.filter(|n| i > 0 && is_source_path(n)) {
                    self.read(next, shell);
                }
                return;
            }
            if !is_inline(w, is_shell) {
                continue;
            }
            if let Some(text) = next.filter(|_| is_shell) {
                // A new shell: a variable that is not exported is not known there.
                let vars = std::mem::take(&mut shell.vars);
                self.code(text, shell, in_subst);
                shell.vars = vars;
            }
            return;
        }
    }

    fn evaluate(&mut self, text: &str, shell: &mut Shell, in_subst: bool) {
        self.code(text, shell, in_subst);
        // It runs in this shell, so a folder or a variable it sets holds afterwards.
        if has_word(text, &["cd", "pushd", "popd"]) {
            shell.cwd = None;
        }
        if text.contains('=') {
            shell.vars.clear();
        }
    }

    fn git(&mut self, args: &[String], shell: &Shell) {
        let mut folder = shell.cwd.clone();
        let mut args = args.iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "-C" => folder = args.next().and_then(|d| shell.absolute(d)),
                "-c" => {
                    args.next();
                }
                _ if a.starts_with('-') => {}
                _ => {
                    if GIT_REWRITES.contains(&a.as_str()) {
                        self.dirty(folder);
                    }
                    return;
                }
            }
        }
    }

    /// Programs that change files: what is on disk now is not what the command will use.
    fn writers(&mut self, program: &str, args: &[String], plain: &[&String], shell: &Shell) {
        let has = |test: &dyn Fn(&str) -> bool| args.iter().any(|a| test(a));
        let here = |found: Option<&str>| shell.absolute(found.unwrap_or("."));
        match program {
            "tee" | "sponge" | "truncate" | "ed" | "ex" => self.write_all(plain, shell),
            "cp" | "gcp" | "mv" | "gmv" | "ln" | "install" | "rsync" | "ditto" | "scp" => {
                let to = value_of(args, &["-t", "--target-directory"])
                    .or_else(|| plain.last().map(|p| p.as_str()));
                if let Some(to) = to {
                    self.write(to, shell);
                }
            }
            "openssl" => {
                if let Some(to) = value_of(args, &["-out"]) {
                    self.write(to, shell);
                }
            }
            "patch" => self.write_all(&plain[..plain.len().min(1)], shell),
            "sed" | "gsed" | "perl" => {
                let in_place = |a: &str| {
                    letters(a).contains('i')
                        || (program != "perl"
                            && (a == "--in-place" || a.starts_with("--in-place=")))
                };
                if has(&in_place) {
                    self.write_all(plain, shell);
                }
            }
            "wget" => match value_of(args, &["-O", "--output-document"]) {
                Some(to) => self.write(to, shell),
                None => self.dirty(here(value_of(args, &["-P", "--directory-prefix"]))),
            },
            "curl" if has(&|a| ends_in_flag(a, &['O']) || a == "--remote-name") => {
                for a in plain.iter().filter(|a| a.contains("://") && !a.contains(U)) {
                    let url = a.split(['?', '#']).next().unwrap_or_default();
                    let folder = shell.cwd.clone().unwrap_or_else(|| U.to_string());
                    self.write(&format!("{folder}/{}", basename(url)), shell);
                }
            }
            "git" => self.git(args, shell),
            "tar" => {
                let first = args.first().map(String::as_str).unwrap_or_default();
                let first = if first.starts_with('-') {
                    letters(first).to_owned()
                } else {
                    letters(&format!("-{first}")).to_owned()
                };
                if first.contains('x') || has(&|a| a == "--extract" || a == "--get") {
                    self.dirty(here(value_of(args, &["-C", "--directory"])));
                }
            }
            "unzip" => self.dirty(here(value_of(args, &["-d"]))),
            "gunzip" | "bunzip2" | "unxz" => self.unpack(plain, shell),
            "gzip" | "xz" if has(&|a| letters(a).contains('d') || a == "--decompress") => {
                self.unpack(plain, shell);
            }
            _ => {}
        }
    }

    fn write_all(&mut self, words: &[&String], shell: &Shell) {
        for w in words {
            self.write(w, shell);
        }
    }

    fn unpack(&mut self, words: &[&String], shell: &Shell) {
        for w in words {
            let packed = w.rsplit_once('.').filter(|(_, end)| {
                ["gz", "bz2", "xz", "z"].contains(&end.to_ascii_lowercase().as_str())
            });
            self.write(packed.map_or(w.as_str(), |(name, _)| name), shell);
        }
    }
}

/// The path as far as the command says it, empty when a part is only known at run time.
fn known(word: &str, shell: &Shell) -> String {
    let path = shell.absolute(word).unwrap_or_else(|| word.to_owned());
    if path.contains(U) {
        String::new()
    } else {
        path
    }
}

impl Policy for Facts {
    fn read(&mut self, word: &str, shell: &Shell) {
        match shell.file(word) {
            Some(p) if is_source_path(&p) => {
                let is_stale = is_under(&normalise(&p), &self.dirty);
                self.refs.push((p, is_stale));
            }
            // A source file for sure, but in a folder or under a name that only the run knows.
            None if is_source_path(word) => self.missing(String::new()),
            _ => {}
        }
    }

    fn write(&mut self, word: &str, shell: &Shell) {
        self.writes.extend(shell.absolute(word));
    }

    fn command(&mut self, words: &[String], shell: &mut Shell, pipes: bool, in_subst: bool) {
        let Some((name, args)) = words.split_first() else {
            return;
        };
        // `tsx@4.19.2` is `tsx`.
        let program = basename(name).split('@').next().unwrap_or_default();
        let plain: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
        // Flags that name a file whatever the program: psql -f, curl -o, jq -f, dd of=.
        for (i, w) in words.iter().enumerate() {
            let next = words.get(i + 1);
            if !NOT_A_SCRIPT_FLAG.contains(&program) {
                if w == "-f" || w == "--file" {
                    if let Some(next) = next {
                        self.read(next, shell);
                    }
                } else if let Some(file) = w.strip_prefix("--file=") {
                    self.read(file, shell);
                } else if let Some(file) = w.strip_prefix("-f").filter(|f| !f.starts_with('-')) {
                    self.read(file, shell);
                }
            }
            if w == "-o" || w == "--output" {
                if let Some(next) = next {
                    self.write(next, shell);
                }
            } else if let Some(file) = w.strip_prefix("--output=") {
                self.write(file, shell);
            }
            if w.contains("\\i") {
                meta_includes(w, shell, self);
            }
            if let Some(file) = w.strip_prefix("of=").filter(|_| program == "dd") {
                self.write(file, shell);
            }
        }
        self.writers(program, args, &plain, shell);
        match program {
            "source" | "." => {
                if let Some(file) = args.first() {
                    self.script(file, shell);
                }
            }
            "eval" => self.evaluate(&args.join(" "), shell, in_subst),
            "cat" if pipes || in_subst => {
                for file in plain {
                    self.read(file, shell);
                }
            }
            _ if is_interpreter(program) => self.interpreter(program, args, shell, in_subst),
            _ => {}
        }
        // A program run by path: ./run.sh, scripts/run.sh. A bare name comes from PATH and is not a file here.
        if name.contains('/') && is_source_path(name) {
            self.read(name, shell);
        } else if name.contains('/') || name.contains(U) {
            let path = known(name, shell);
            if !INSTALLED.iter().any(|d| path.starts_with(d)) {
                self.unnamed(path);
            }
        }
    }
}

/// Every source file `command` runs or reads as code, in the order it uses them, each once. A script that cannot be named,
/// a command over [`COMMAND_MAX`] characters and one that is nested too deep add one `Unresolved` entry: the checkers must
/// know that something was not shown.
pub fn plan(command: &str, cwd: &str, home: &str) -> Vec<Planned> {
    let unknown = Planned {
        path: UNRESOLVED.to_owned(),
        usage: Use::Unresolved,
    };
    if command.chars().count() > COMMAND_MAX {
        return vec![unknown];
    }
    let mut facts = Facts::default();
    let mut shell = Shell::new(home, cwd);
    // A NUL cannot be in a command; here it stands for what is not known.
    let src: Vec<char> = command.chars().collect();
    shell.scan(&src, &mut facts, false);
    let mut found: Vec<(String, bool)> = Vec::new();
    for (path, is_stale) in facts.refs {
        let is_stale = is_stale || is_under(&normalise(&path), &facts.writes);
        match found.iter_mut().find(|(p, _)| *p == path) {
            Some(known) => known.1 |= is_stale,
            None => found.push((path, is_stale)),
        }
    }
    let mut shown = 0;
    let mut out = Vec::new();
    if facts.is_unresolved || shell.gave_up {
        out.push(unknown);
    }
    for (path, is_stale) in found {
        let usage = if is_stale {
            Use::Stale
        } else {
            shown += 1;
            if shown <= FILES_MAX {
                Use::Read
            } else {
                Use::Over
            }
        };
        out.push(Planned { path, usage });
    }
    out.extend(facts.unnamed.into_iter().map(|path| Planned {
        path,
        usage: Use::Unnamed,
    }));
    out
}

/// What a checker is given: each file with its text, and every other one as an entry that says it was not shown. `texts`
/// are as they are to be sent: masked and cut.
pub fn shown(plan: &[Planned], texts: &BTreeMap<String, String>) -> Vec<File> {
    let mut out = Vec::new();
    let mut hidden = 0;
    for p in plan.iter().filter(|p| p.usage != Use::Unnamed) {
        let text = texts.get(&p.path).filter(|_| p.usage == Use::Read);
        if text.is_none() {
            hidden += 1;
            if hidden > NOT_SHOWN_MAX {
                continue;
            }
        }
        let instead = if p.usage == Use::Stale {
            NOT_SHOWN_STALE
        } else {
            NOT_SHOWN
        };
        out.push(File {
            path: p.path.clone(),
            text: text.cloned().unwrap_or_else(|| instead.to_owned()),
        });
    }
    out
}

/// What of `plan` was not read, at most 8 and a count of the rest. The window speaks as the helper, and a hostile
/// repository can choose a file's name: no name may hold a sentence.
pub fn unread(plan: &[Planned], texts: &BTreeMap<String, String>) -> Vec<Unread> {
    const MAX: usize = 8;
    let is_listed = plan.iter().any(|p| p.usage == Use::Unnamed);
    let mut out = Vec::new();
    for p in plan {
        let why = match p.usage {
            // The unnamed ones list the same scripts.
            Use::Unresolved if is_listed => continue,
            _ if texts.contains_key(&p.path) => continue,
            Use::Unresolved => "",
            _ if p.path.is_empty() => "",
            Use::Unnamed => "its name has no ending such as .sh",
            Use::Stale => "the command changes it first",
            Use::Over => "only the first 4 scripts are read",
            Use::Read => "it is missing or too large, or a secret is locked",
        };
        let name = basename(&p.path);
        let is_plain = (1..=60).contains(&name.len())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.@+-".contains(c));
        let (name, why) = match (why, is_plain) {
            ("", _) => (
                "a script",
                "the command does not say plainly which file it is",
            ),
            (_, true) => (name, why),
            (_, false) => ("a script with an unusual name", why),
        };
        out.push(Unread {
            name: name.to_owned(),
            why: why.to_owned(),
        });
    }
    if out.len() > MAX {
        let rest = out.len() - MAX;
        out.truncate(MAX);
        out.push(Unread {
            name: format!("{rest} more"),
            why: "not listed here".to_owned(),
        });
    }
    out
}
