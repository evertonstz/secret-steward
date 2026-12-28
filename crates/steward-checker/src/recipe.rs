//! Task runners (`npm run`, `make`, `just` and `task`, with a target). What they run is written in a recipe file, not in
//! the command, so the recipe is shown to the checkers like a script, and the lines its target runs are read like the
//! command itself. What cannot be told for sure (a flag not known here, a target not found, a shell set by the recipe) is
//! said, never guessed.
//!
//! Own code, not a library: the lines of one target are a few lines to find, and the checkers see the whole file anyway.
//! `makefile-lossless` parses Makefiles fully but brings `rowan`; no crate reads justfiles. A Taskfile is YAML: it is shown,
//! not followed, rather than add a YAML parser.

use serde_json::Value;

/// The names a recipe file may have. The helper opens a file with one of them, as it opens a script by its ending.
pub use steward_check::files::is_recipe_path;

/// Which file a runner reads, which target of it runs, and where.
#[derive(Debug)]
pub struct Recipe {
    /// Where to look, first first: the runner takes the first that is there. Relative to the folder the command runs in.
    pub files: Vec<String>,
    /// The targets asked for, in order; none for the runner's default.
    pub targets: Vec<String>,
    /// The runner looks in parent folders too when there is none here (npm, just, task).
    pub searches_up: bool,
    /// The folder the target's lines run in, relative to the command's. None: the recipe file's own folder.
    pub runs_in: Option<String>,
    /// A flag that moves the recipe, swaps its shell or is not known here: what runs is not known.
    pub is_hidden: bool,
}

/// What a recipe's target runs, when that can be told.
#[derive(Debug, PartialEq, Eq)]
pub enum Lines {
    Known(Vec<String>),
    /// A target that is not found, a default set elsewhere, a shell or folder the recipe sets: what runs is not known.
    Unknown,
}

/// Their own commands, which run no script of the project.
const NODE_OWN: &[&str] = &[
    "add", "audit", "bin", "cache", "ci", "config", "create", "dedupe", "dlx", "exec", "explain",
    "fetch", "global", "help", "i", "import", "info", "init", "install", "licenses", "link",
    "list", "login", "logout", "ls", "node", "outdated", "owner", "patch", "plugin", "prune",
    "rebuild", "remove", "rm", "root", "search", "set", "setup", "store", "tag", "team", "unlink",
    "up", "update", "upgrade", "version", "view", "whoami", "why", "x",
];

/// Commands of npm, pnpm and yarn that run a script of the same name, with its `pre` and `post`.
fn lifecycle(word: &str) -> Option<&'static str> {
    Some(match word {
        "test" | "t" | "tst" => "test",
        "start" => "start",
        "stop" => "stop",
        "restart" => "restart",
        "publish" => "publish",
        "pack" => "pack",
        _ => return None,
    })
}

/// Flags of npm, pnpm, yarn and bun after which the folder, the package or the shell is not the one the command shows.
fn hides(arg: &str) -> bool {
    let flag = arg.split('=').next().unwrap_or_default();
    matches!(
        flag,
        "--prefix"
            | "-C"
            | "--dir"
            | "--cwd"
            | "--filter"
            | "-F"
            | "-w"
            | "--workspace"
            | "--workspaces"
            | "-ws"
            | "--include-workspace-root"
            | "-r"
            | "--recursive"
            | "--userconfig"
            | "--globalconfig"
            | "--script-shell"
            | "--node-options"
    )
}

/// A word that names a file to run, not a script: `bun run a.ts`, `yarn ./x`.
fn is_file_word(word: &str) -> bool {
    word.contains('/') || steward_check::files::is_source_path(word)
}

/// The first word that is no flag and no flag's value (`--prefix ../x`).
fn first_plain(args: &[String]) -> Option<(usize, &str)> {
    let mut k = 0;
    while let Some(a) = args.get(k) {
        if !a.starts_with('-') {
            return Some((k, a.as_str()));
        }
        let takes_value = hides(a)
            && !a.contains('=')
            && !matches!(
                a.as_str(),
                "-r" | "--recursive" | "--workspaces" | "-ws" | "--include-workspace-root"
            );
        k += if takes_value { 2 } else { 1 };
    }
    None
}

fn node(program: &str, args: &[String]) -> Option<Recipe> {
    let own = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let is_flagged = args[..own].iter().any(|a| hides(a));
    let target = || -> Option<Result<String, ()>> {
        let (i, sub) = first_plain(args)?;
        let rest = &args[i + 1..];
        Some(Ok(match sub {
            "run" | "run-script" | "rum" | "urn" => {
                let (_, name) = first_plain(rest)?;
                if is_file_word(name) {
                    return None;
                }
                name.to_owned()
            }
            // Another package's script.
            "workspace" | "workspaces" => return Some(Err(())),
            _ if program == "bun" => return None,
            _ => match lifecycle(sub) {
                Some(name) => name.to_owned(),
                // `yarn release`, `pnpm db:push`: a script of the package, or one of its programs.
                None if program != "npm" && !NODE_OWN.contains(&sub) && !is_file_word(sub) => {
                    sub.to_owned()
                }
                None => return None,
            },
        }))
    };
    let (targets, is_hidden) = match target() {
        Some(Ok(t)) => (vec![t], is_flagged),
        Some(Err(())) => (Vec::new(), true),
        // A flag that moves the package may also have taken the word that names the script.
        None if is_flagged => (Vec::new(), true),
        None => return None,
    };
    Some(Recipe {
        files: vec!["package.json".to_owned()],
        targets,
        searches_up: true,
        runs_in: None,
        is_hidden,
    })
}

/// The value of a flag that takes one, as `-C dir`, `-Cdir` or `--directory=dir`. The last one counts, as in make.
fn flag_value(args: &[String], short: &str, long: &str) -> Option<String> {
    let mut found = None;
    for (i, a) in args.iter().enumerate() {
        if a == short || a == long {
            found = args.get(i + 1).cloned();
        } else if let Some(v) = a.strip_prefix(&format!("{long}=")) {
            found = Some(v.to_owned());
        } else if short.len() == 2
            && let Some(v) = a.strip_prefix(short).filter(|v| !v.is_empty())
        {
            found = Some(v.to_owned());
        }
    }
    found
}

/// The flags of a runner: how many words each takes after it. A flag not listed here hides the target: it may take a
/// value that would be read as one.
struct Flags<'a> {
    with_value: &'a [&'a str],
    with_two: &'a [&'a str],
    /// Takes a number when one follows (`make -j 4`, `make -j`).
    with_number: &'a [&'a str],
    plain: &'a [&'a str],
}

/// The words that are neither a flag, a flag's value nor `NAME=value`, and whether every flag was known.
fn targets_after(args: &[String], flags: &Flags) -> (Vec<String>, bool) {
    let mut k = 0;
    let mut is_known = true;
    let mut out = Vec::new();
    while let Some(a) = args.get(k) {
        let name = a.split('=').next().unwrap_or_default();
        k += 1;
        if !a.starts_with('-') {
            if !a.contains('=') {
                out.push(a.clone());
            }
            continue;
        }
        if a.contains('=') && (flags.with_value.contains(&name) || flags.plain.contains(&name)) {
            continue;
        }
        if flags.with_value.contains(&name) {
            k += 1;
        } else if flags.with_two.contains(&name) {
            k += 2;
        } else if flags.with_number.contains(&name) {
            if args
                .get(k)
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.'))
            {
                k += 1;
            }
        } else if !flags.plain.contains(&name) && !is_short_with_value(a, flags) {
            is_known = false;
        }
    }
    (out, is_known)
}

/// `-Cdir`, `-j4`: a short flag and its value in one word.
fn is_short_with_value(word: &str, flags: &Flags) -> bool {
    word.len() > 2
        && !word.starts_with("--")
        && flags
            .with_value
            .iter()
            .chain(flags.with_number)
            .any(|f| f.len() == 2 && word.starts_with(f))
}

fn in_folder(folder: Option<&str>, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|n| folder.map_or_else(|| (*n).to_owned(), |d| format!("{d}/{n}")))
        .collect()
}

const MAKE_FLAGS: Flags = Flags {
    with_value: &[
        "-C",
        "-f",
        "-I",
        "-o",
        "-W",
        "--directory",
        "--file",
        "--makefile",
        "--include-dir",
        "--old-file",
        "--assume-old",
        "--what-if",
        "--new-file",
        "--assume-new",
    ],
    with_two: &[],
    with_number: &["-j", "-l", "--jobs", "--load-average", "--max-load"],
    plain: &[
        "-s",
        "--silent",
        "--quiet",
        "-k",
        "--keep-going",
        "-B",
        "--always-make",
        "-e",
        "--environment-overrides",
        "-i",
        "--ignore-errors",
        "-r",
        "--no-builtin-rules",
        "-R",
        "--no-builtin-variables",
        "-w",
        "--print-directory",
        "--no-print-directory",
        "-O",
        "--output-sync",
        "--warn-undefined-variables",
    ],
};

const JUST_FLAGS: Flags = Flags {
    with_value: &[
        "-f",
        "-d",
        "--justfile",
        "--working-directory",
        "--shell",
        "--shell-arg",
        "--dotenv-filename",
        "--dotenv-path",
        "--color",
        "--chooser",
        "--command-color",
    ],
    with_two: &["--set"],
    with_number: &[],
    plain: &[
        "-q",
        "--quiet",
        "-v",
        "--verbose",
        "--yes",
        "--no-deps",
        "--unstable",
        "--no-dotenv",
        "--shell-command",
        "--highlight",
        "--no-highlight",
        "-n",
        "--dry-run",
        "--timestamp",
    ],
};

/// The recipe a command of `program` reads, when it runs one.
pub fn of(program: &str, args: &[String]) -> Option<Recipe> {
    match program {
        "npm" | "pnpm" | "yarn" | "bun" => node(program, args),
        "make" | "gmake" => {
            let folder = flag_value(args, "-C", "--directory");
            // `-f` names the file, not the folder: the lines still run where make runs.
            let named = flag_value(args, "-f", "--file")
                .or_else(|| flag_value(args, "--makefile", "--makefile"));
            let count = |shorts: &[&str], longs: &[&str]| {
                args.iter()
                    .filter(|a| {
                        longs
                            .iter()
                            .any(|l| *a == l || a.starts_with(&format!("{l}=")))
                            || shorts
                                .iter()
                                .any(|s| a.starts_with(s) && !a.starts_with("--"))
                    })
                    .count()
            };
            // `-C a -C b` goes to a/b, and each `-f` adds rules: more than one is not followed.
            let is_repeated = count(&["-C"], &["--directory"]) > 1
                || count(&["-f"], &["--file", "--makefile"]) > 1;
            let files = named.map_or_else(
                || in_folder(folder.as_deref(), &["GNUmakefile", "makefile", "Makefile"]),
                |f| in_folder(folder.as_deref().filter(|_| !f.starts_with('/')), &[&f]),
            );
            let (targets, is_known) = targets_after(args, &MAKE_FLAGS);
            Some(Recipe {
                files,
                targets,
                searches_up: false,
                runs_in: Some(folder.unwrap_or_else(|| ".".to_owned())),
                is_hidden: !is_known || is_repeated,
            })
        }
        "just" => {
            let folder = flag_value(args, "-d", "--working-directory");
            let named = flag_value(args, "-f", "--justfile");
            let searches_up = named.is_none() && folder.is_none();
            let files = named.map_or_else(
                || in_folder(folder.as_deref(), &["justfile", "Justfile", ".justfile"]),
                |f| vec![f],
            );
            let (mut targets, is_known) = targets_after(args, &JUST_FLAGS);
            // The words after the first may be its arguments or more recipes: only the justfile tells.
            let is_more = targets.len() > 1;
            targets.truncate(1);
            Some(Recipe {
                files,
                targets,
                searches_up,
                runs_in: folder,
                is_hidden: !is_known || is_more,
            })
        }
        "task" => {
            let folder = flag_value(args, "-d", "--dir");
            let named = flag_value(args, "-t", "--taskfile");
            let searches_up = named.is_none() && folder.is_none();
            let files = named.map_or_else(
                || {
                    in_folder(
                        folder.as_deref(),
                        &[
                            "Taskfile.yml",
                            "taskfile.yml",
                            "Taskfile.yaml",
                            "taskfile.yaml",
                        ],
                    )
                },
                |f| vec![f],
            );
            Some(Recipe {
                files,
                targets: Vec::new(),
                searches_up,
                runs_in: None,
                is_hidden: false,
            })
        }
        _ => None,
    }
}

/// How many targets of one Makefile or justfile are followed, prerequisites included.
const TARGETS_MAX: usize = 16;

/// The lines the targets run, read from the recipe at `path`. No target: the runner's default.
pub fn lines(path: &str, text: &str, targets: &[String]) -> Lines {
    let name = path.rsplit('/').next().unwrap_or_default();
    if name == "package.json" {
        return Lines::Known(scripts(text, targets.first().map(String::as_str)));
    }
    // A Taskfile is shown whole; what its tasks run is not followed (no YAML parser here).
    if name.to_ascii_lowercase().starts_with("taskfile") {
        return Lines::Unknown;
    }
    let is_just = name.eq_ignore_ascii_case("justfile") || name == ".justfile";
    rules_of(text, targets, is_just)
}

/// Lines of a script that is missing, or JSON that is no package, run nothing: npm stops there.
fn scripts(text: &str, target: Option<&str>) -> Vec<String> {
    let Some(target) = target else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let names: Vec<String> = match target {
        "publish" => [
            "prepublishOnly",
            "prepack",
            "prepare",
            "prepublish",
            "publish",
            "postpack",
            "postpublish",
        ]
        .map(str::to_owned)
        .to_vec(),
        "pack" => ["prepack", "prepare", "pack", "postpack"]
            .map(str::to_owned)
            .to_vec(),
        // With no script of that name, npm restart runs stop and start.
        "restart" if json["scripts"]["restart"].is_null() => [
            "prerestart",
            "prestop",
            "stop",
            "poststop",
            "prestart",
            "start",
            "poststart",
            "postrestart",
        ]
        .map(str::to_owned)
        .to_vec(),
        t => vec![format!("pre{t}"), t.to_owned(), format!("post{t}")],
    };
    let mut out: Vec<String> = names
        .iter()
        .filter_map(|n| json["scripts"][n].as_str().map(str::to_owned))
        .collect();
    // With no start script, npm start runs `node server.js`.
    if matches!(target, "start" | "restart") && json["scripts"]["start"].is_null() {
        out.push("node server.js".to_owned());
    }
    out
}

struct Rule {
    names: Vec<String>,
    needs: Vec<String>,
    body: Vec<String>,
}

/// A line outside a recipe body that changes where or how the lines run, which target is the default, or brings rules
/// from elsewhere: none of that is followed, so what runs is not known.
fn is_setting(line: &str, is_just: bool, has_target: bool) -> bool {
    let words: Vec<&str> = line
        .split(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '=' | '+' | '?' | '[' | ']' | '(' | ')' | ',')
        })
        .filter(|w| !w.is_empty())
        .collect();
    let has = |w: &str| words.contains(&w);
    if is_just {
        let set = |what: &str| words.first() == Some(&"set") && words.get(1) == Some(&what);
        return set("shell")
            || set("windows-shell")
            || set("working-directory")
            // `mod name` and `import 'x'` have no colon; a recipe named `mod:` has one.
            || matches!(words.first(), Some(&("import" | "mod"))) && !line.contains(':')
            || line.starts_with('[')
                && (has("no-cd")
                    || has("working-directory")
                    || has("script")
                    || has("default") && !has_target);
    }
    let value = line.split_once('=').map_or("", |(_, v)| v.trim());
    // A shell that reads the lines as bash does, and flags that only change what make prints, change nothing here.
    let is_plain_shell = matches!(value, "/bin/sh" | "/bin/bash" | "sh" | "bash");
    let is_quiet = value.split_whitespace().all(|f| {
        matches!(
            f,
            "-s" | "--silent"
                | "--quiet"
                | "--no-print-directory"
                | "-w"
                | "--print-directory"
                | "-r"
                | "--no-builtin-rules"
                | "-R"
                | "--no-builtin-variables"
                | "--warn-undefined-variables"
        )
    });
    has("SHELL") && !is_plain_shell
        || has(".SHELLFLAGS")
        || has(".ONESHELL")
        || has(".DEFAULT_GOAL") && !has_target
        || has("MAKEFLAGS") && !is_quiet
        || has("MAKEFILES")
        || matches!(words.first(), Some(&("include" | "-include" | "sinclude")))
        // A pattern rule (`%.o: %.c`) or a suffix rule (`.c.o:`) may run for any prerequisite.
        || line.split_once(':').is_some_and(|(head, _)| {
            head.contains('%') || head.trim().starts_with('.') && head.trim().matches('.').count() >= 2
        })
}

/// A Makefile or justfile: a header `name more: prerequisites` and the indented lines under it.
fn rules_of(text: &str, targets: &[String], is_just: bool) -> Lines {
    // `a \` and the next line are one line.
    let joined = text.replace("\\\n", " ");
    let mut rules: Vec<Rule> = Vec::new();
    let mut aliases: Vec<(String, String)> = Vec::new();
    let mut is_open = false;
    for line in joined.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // A recipe with a `#!` line is run by that program, not by a shell.
        if is_just && is_open && trimmed.starts_with("#!") {
            return Lines::Unknown;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if is_open && let Some(rule) = rules.last_mut() {
                rule.body
                    .push(trimmed.trim_start_matches(['@', '-', '+']).to_owned());
            }
            continue;
        }
        is_open = false;
        if is_setting(trimmed, is_just, !targets.is_empty()) {
            return Lines::Unknown;
        }
        if is_just && let Some(rest) = trimmed.strip_prefix("alias ") {
            if let Some((name, to)) = rest.split_once(":=") {
                aliases.push((name.trim().to_owned(), to.trim().to_owned()));
            }
            continue;
        }
        let Some((head, after)) = line.split_once(':') else {
            continue;
        };
        // `A := b`, `A ::= b`, `set x := y`: a variable, not a target.
        if after.starts_with('=') || (!is_just && head.contains('=')) || head.starts_with("set ") {
            continue;
        }
        // A justfile dependency with arguments, `(build "x")`, is not followed.
        if is_just && after.contains('(') {
            return Lines::Unknown;
        }
        // `target: needs ; line`: the first line is on the header.
        let (needs, inline) = match after.split_once(';') {
            Some((n, l)) => (n, Some(l.trim().to_owned())),
            None => (after, None),
        };
        let names: Vec<String> = if is_just {
            head.split_whitespace()
                .next()
                .map(|n| n.trim_start_matches('@').to_owned())
                .into_iter()
                .collect()
        } else {
            head.split_whitespace().map(str::to_owned).collect()
        };
        let needs = needs
            .split_whitespace()
            .take_while(|w| !w.starts_with('#'))
            .filter(|w| *w != "|" && !w.starts_with("&&"))
            .map(str::to_owned)
            .collect();
        rules.push(Rule {
            names,
            needs,
            body: inline.into_iter().collect(),
        });
        is_open = true;
    }
    let first = || {
        rules
            .iter()
            .flat_map(|r| r.names.iter())
            .find(|n| !n.starts_with('.'))
            .cloned()
    };
    let named = |name: &str| {
        aliases
            .iter()
            .find(|(a, _)| a == name)
            .map_or_else(|| name.to_owned(), |(_, to)| to.clone())
    };
    let asked: Vec<String> = if targets.is_empty() {
        first().into_iter().collect()
    } else {
        targets.iter().map(|t| named(t)).collect()
    };
    if asked.is_empty() {
        return Lines::Known(Vec::new());
    }
    let mut todo: Vec<(String, bool)> = asked.into_iter().rev().map(|t| (t, true)).collect();
    let mut seen: Vec<String> = Vec::new();
    let mut followed = 0;
    let mut out = Vec::new();
    while let Some((name, is_asked)) = todo.pop() {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        let found: Vec<&Rule> = rules.iter().filter(|r| r.names.contains(&name)).collect();
        // A target asked for with no rule may be a file, or a pattern rule's: what runs is not known. Prerequisites that
        // are files of the project (`main.o`, `src/x.c`) have no rule either, and run nothing of their own.
        if found.is_empty() {
            if is_asked {
                return Lines::Unknown;
            }
            continue;
        }
        followed += 1;
        if followed > TARGETS_MAX {
            return Lines::Unknown;
        }
        for rule in found {
            out.extend(rule.body.iter().cloned());
            todo.extend(rule.needs.iter().rev().map(|n| (named(n), false)));
        }
    }
    Lines::Known(out)
}
