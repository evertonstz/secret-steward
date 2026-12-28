//! Which local files a command runs or reads as code, so that the checkers can read them with the command.
//!
//! Conservative: a path counts only when it is fully known from the command's own text. Anything built at run time (an
//! unknown variable, a glob, a backtick, a brace list) is not followed; where it names a script, that is said.
//!
//! Here and not in the helper: the parser reads text that others wrote, and one line of it can keep the parser busy for
//! ever (some thirty `(` that never close). The helper ends this program when it is late, and says that nobody read the
//! command.

use std::{collections::BTreeMap, thread};

use steward_check::{
    files::{COMMAND_MAX, FILES_MAX, Planned, Use, is_source_path},
    job::RecipeFile,
};

use crate::{
    recipe,
    shell::{Policy, Shell, U, basename, meta_includes, normalise},
};

/// Enough for [`COMMAND_MAX`] characters of nothing but `{`. Only the part that is used takes memory.
const STACK: usize = 1 << 30;
/// How many levels of `eval '...'` and `bash -c '...'` inside each other are read.
const CODE_DEPTH_MAX: usize = 4;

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
    /// The recipe files as the helper found them, by path: what their targets run is planned too.
    recipes: BTreeMap<String, RecipeFile>,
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

    /// A task runner: its recipe file is shown, and what the target runs is read like the command, once the helper sent
    /// the recipe. Of the names a runner looks for, the first that is there counts.
    fn runner(&mut self, program: &str, args: &[String], shell: &Shell) {
        let Some(r) = recipe::of(program, args) else {
            return;
        };
        if r.is_hidden {
            self.missing(String::new());
        }
        for file in &r.files {
            let Some(path) = shell.file(file) else {
                self.missing(String::new());
                return;
            };
            let found = self.recipes.get(&path).cloned();
            if found == Some(RecipeFile::Absent) {
                continue;
            }
            let is_stale = is_under(&normalise(&path), &self.dirty);
            self.refs.push((path.clone(), is_stale));
            let text = match found {
                // Not looked at yet: the helper reads it and asks again. The names after it may be the one.
                None | Some(RecipeFile::Absent) => continue,
                // The helper names it as not read.
                Some(RecipeFile::Unread) => return,
                Some(RecipeFile::Text(text)) => text,
            };
            let own = path.rsplit_once('/').map_or("", |(d, _)| d);
            let folder = match &r.runs_in {
                Some(f) => shell.file(f),
                None => Some(if own.is_empty() {
                    "/".to_owned()
                } else {
                    own.to_owned()
                }),
            };
            match (folder, recipe::lines(&path, &text, &r.targets)) {
                (Some(folder), recipe::Lines::Known(lines)) => {
                    for line in lines {
                        let mut inner = shell.at(&folder);
                        self.code(&line, &mut inner, true, false);
                        // A line the parser gave up on was not read.
                        if inner.gave_up {
                            self.missing(String::new());
                        }
                    }
                }
                _ => self.missing(String::new()),
            }
            return;
        }
        // None here: a runner that looks in parent folders takes one there, which is not read.
        let is_none_here = r.files.iter().all(|f| {
            shell
                .file(f)
                .is_some_and(|p| self.recipes.get(&p) == Some(&RecipeFile::Absent))
        });
        if r.searches_up && is_none_here {
            self.missing(String::new());
        }
    }

    /// Code in a word: `bash -c '...'`, `eval '...'`. It is read like the command itself.
    /// `is_new`: a new shell, where a variable that is not exported is not known.
    fn code(&mut self, text: &str, shell: &mut Shell, is_new: bool, in_subst: bool) {
        if self.depth >= CODE_DEPTH_MAX || starts_unknown(text) {
            self.missing(String::new());
        }
        if self.depth >= CODE_DEPTH_MAX {
            return;
        }
        self.depth += 1;
        if is_new {
            shell.scan_new(text, self, in_subst);
        } else {
            shell.scan_sub(text, self, in_subst);
        }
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
                self.code(text, shell, true, in_subst);
            }
            return;
        }
    }

    fn evaluate(&mut self, text: &str, shell: &mut Shell, in_subst: bool) {
        self.code(text, shell, false, in_subst);
        // It runs in this shell, so a folder or a variable it sets holds afterwards.
        if has_word(text, &["cd", "pushd", "popd"]) {
            shell.forget_folder();
        }
        if text.contains('=') {
            shell.forget_variables();
        }
    }

    fn git(&mut self, args: &[String], shell: &Shell) {
        let mut folder = shell.cwd().map(str::to_owned);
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
                    let folder = shell.cwd().map_or_else(|| U.to_string(), str::to_owned);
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
        self.runner(program, args, shell);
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
    plan_with(command, cwd, home, &BTreeMap::new())
}

/// [`plan`], with the recipe files the helper read (`recipe.rs`): what their targets run is found too.
pub fn plan_with(
    command: &str,
    cwd: &str,
    home: &str,
    recipes: &BTreeMap<String, RecipeFile>,
) -> Vec<Planned> {
    let unknown = Planned::unresolved();
    // A NUL cannot be in a command; here it stands for what is not known.
    if command.chars().count() > COMMAND_MAX || command.contains(U) {
        return vec![unknown];
    }
    let mut facts = Facts {
        recipes: recipes.clone(),
        ..Facts::default()
    };
    let mut shell = Shell::new(home, cwd);
    // The parser calls itself for each `{` or `if` inside another.
    let is_read = thread::scope(|s| {
        let read = || shell.scan(command, &mut facts, false);
        let thread = thread::Builder::new().stack_size(STACK);
        thread.spawn_scoped(s, read).is_ok_and(|t| t.join().is_ok())
    });
    let mut found: Vec<(String, bool)> = Vec::new();
    for (path, is_stale) in facts.refs {
        let is_stale = is_stale || is_under(&normalise(&path), &facts.writes);
        match found.iter_mut().find(|(p, _)| *p == path) {
            Some(known) => known.1 |= is_stale,
            None => found.push((path, is_stale)),
        }
    }
    // Recipe files are counted apart: a runner looks for several names, and the ones that are not there take no place.
    let (mut shown, mut recipes) = (0, 0);
    let mut out = Vec::new();
    if !is_read || facts.is_unresolved || shell.gave_up {
        out.push(unknown);
    }
    for (path, is_stale) in found {
        let usage = if is_stale {
            Use::Stale
        } else {
            let count = if recipe::is_recipe_path(&path) {
                &mut recipes
            } else {
                &mut shown
            };
            *count += 1;
            if *count <= FILES_MAX {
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
