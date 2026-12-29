//! What the program and the plugin both say, in Rust and in TypeScript, must be the same: no compiler sees both (D68).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, fs, path::Path};

use secret_steward::{
    setup::INSTALLED,
    wire::{Call, PROTOCOL},
};
use serde_json::{Map, Value, json};
use steward_core::{asks, model::Level, policy};

fn file(path: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The text between `const NAME = ` and the end of the line, without quotes.
fn constant(path: &str, name: &str) -> String {
    let text = file(path);
    let (_, rest) = text
        .split_once(&format!("const {name} = "))
        .unwrap_or_else(|| panic!("{path} has no {name}"));
    rest.lines().next().unwrap().trim_matches('\'').to_owned()
}

#[test]
fn the_limits_are_the_same() {
    for (path, name, ours) in [
        ("rules", "RULES_MAX", policy::RULES_MAX),
        ("rules", "RULE_TEXT_MAX", policy::RULE_MAX),
        ("describe", "DESCRIPTION_MAX", policy::DESCRIPTION_MAX),
        ("registry", "PROGRAMS_MAX", policy::PROGRAMS_MAX),
    ] {
        let theirs = constant(&format!("plugin/hooks/lib/{path}.ts"), name);
        assert_eq!(theirs, ours.to_string(), "{name} in {path}.ts");
    }
}

#[test]
fn the_plugin_starts_the_installed_program_and_speaks_its_protocol() {
    let helper = "plugin/hooks/lib/helper.ts";
    assert_eq!(
        constant(helper, "HELPER"),
        format!("{INSTALLED}/bin/secret-steward")
    );
    assert_eq!(constant(helper, "PROTOCOL"), PROTOCOL.to_string());
    let docs = file("docs/protocol.md");
    assert!(docs.contains(&format!("Protocol number: **{PROTOCOL}**")));
    assert!(docs.contains(&format!("{INSTALLED}/bin/secret-steward")));
}

/// The text between two others, the first of each.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let (_, rest) = text.split_once(from).unwrap_or_else(|| panic!("no {from}"));
    rest.split_once(to).unwrap_or_else(|| panic!("no {to}")).0
}

/// The fields of a TypeScript object type, `a: string; b?: { c: number }[]`, with their types.
fn fields(text: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if c == ';' && depth == 0 {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts
        .iter()
        .filter_map(|p| p.split_once(':'))
        .map(|(n, t)| {
            (
                n.trim().trim_end_matches('?').to_owned(),
                t.trim().to_owned(),
            )
        })
        .collect()
}

/// A value of a TypeScript type, as the plugin could send it.
fn sample(kind: &str) -> Value {
    if let Some(one) = kind.strip_suffix("[]") {
        return json!([sample(one)]);
    }
    if let Some(inner) = kind.strip_prefix('{').and_then(|k| k.strip_suffix('}')) {
        let all = fields(inner).into_iter().map(|(n, t)| (n, sample(&t)));
        return Value::Object(all.collect::<Map<_, _>>());
    }
    match kind {
        "string" | "string | null" => json!("x"),
        "number" => json!(1),
        "boolean" => json!(true),
        "Who" => json!("agent"),
        "Level" => json!("always"),
        "Rule['kind']" => json!("block"),
        "Grant['kind']" => json!("repo"),
        "'mac' | 'page'" => json!("page"),
        "Workspace" => {
            let types = file("plugin/hooks/lib/registry.ts");
            sample(between(&types, "export type Workspace = ", "\n"))
        }
        other => panic!("this test has no example of the type {other}: add one to `sample`"),
    }
}

/// Every name of a request, from the reader itself: it lists what it knows when it is asked for something else.
fn operations() -> BTreeSet<String> {
    let error = serde_json::from_value::<Call>(json!({ "op": "?" })).unwrap_err();
    let text = error.to_string();
    let (_, known) = text.split_once("expected one of ").unwrap();
    known
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// A field that one side renames is dropped without a word where it is optional. So each request of the plugin is read by
/// the program and written again: whatever it sent must still be there.
#[test]
fn the_program_reads_every_request_of_the_plugin() {
    let docs = file("docs/protocol.md");
    let rows: Vec<(BTreeSet<String>, &str)> =
        between(&docs, "## `call` operations", "\n**`protocol`**")
            .lines()
            .filter(|l| l.starts_with("| `"))
            .map(|l| {
                let names = l.split('|').nth(1).unwrap().split('`').skip(1).step_by(2);
                (names.map(str::to_owned).collect(), l)
            })
            .collect();
    let documented: BTreeSet<String> = rows.iter().flat_map(|(n, _)| n.clone()).collect();
    assert_eq!(documented, operations(), "docs/protocol.md, `call`");

    let helper = file("plugin/hooks/lib/helper.ts");
    let mut seen = 0;
    for line in between(&helper, "export type Request =\n", "\n\n").lines() {
        let Some(request) = line.trim().strip_prefix("| {") else {
            continue;
        };
        seen += 1;
        let (op, rest) = request
            .trim_end()
            .strip_suffix('}')
            .unwrap()
            .trim()
            .strip_prefix("op: '")
            .and_then(|r| r.split_once('\''))
            .unwrap();
        let mut sent = Map::from_iter([("op".to_owned(), json!(op))]);
        let row = rows.iter().find(|(n, _)| n.contains(op));
        let row = row
            .unwrap_or_else(|| panic!("the program knows no request {op}"))
            .1;
        for (name, kind) in fields(rest) {
            assert!(row.contains(&name), "docs/protocol.md: {op} has no {name}");
            sent.insert(name, sample(&kind));
        }
        let read: Call = serde_json::from_value(Value::Object(sent.clone()))
            .unwrap_or_else(|e| panic!("the program cannot read {op} of the plugin: {e}"));
        let back = serde_json::to_value(read).unwrap();
        for (name, value) in sent {
            assert_eq!(back.get(&name), Some(&value), "{op}: {name} is lost");
        }
    }
    assert!(seen >= 15, "{seen}");
}

/// Each `--name` in a text.
fn flags(text: &str) -> BTreeSet<String> {
    text.split("--")
        .skip(1)
        .map(|rest| rest.chars().take_while(char::is_ascii_lowercase).collect())
        .filter(|name: &String| !name.is_empty())
        .collect()
}

#[test]
fn the_command_that_runs_a_command_is_the_same() {
    let cli = secret_steward::cli::commands();
    let ours: BTreeSet<String> = cli
        .find_subcommand("run")
        .unwrap()
        .get_arguments()
        .filter_map(|a| a.get_long().map(str::to_owned))
        .collect();
    assert!(cli.find_subcommand("cwd").is_some() && cli.find_subcommand("call").is_some());
    let docs = file("docs/protocol.md");
    let helper = file("plugin/hooks/lib/helper.ts");
    let wrapped = between(&helper, "export const wrapCommand", "\n\n");
    assert_eq!(flags(between(&docs, "'<helper>' run ", "\n")), ours);
    // The helper finds the main worktree itself, so the plugin leaves this one out.
    let sent = &ours - &BTreeSet::from(["main".to_owned()]);
    assert_eq!(flags(wrapped), sent, "wrapCommand in helper.ts");
}

/// A caller names what runs and where, nothing else. A field with which it could say that a check was done, or that the
/// person agreed, would be believed by somebody one day (rule 9): a new one is added here on purpose.
#[test]
fn a_caller_says_only_what_runs_and_where() {
    let wire = file("crates/secret-steward/src/wire.rs");
    let named = |what: &str| {
        between(&wire, &format!("pub struct {what} {{"), "\n}")
            .lines()
            .filter_map(|l| l.trim().strip_prefix("pub "))
            .map(|l| l.split_once(':').unwrap().0.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        named("RunMessage"),
        [
            "ticket",
            "names",
            "command",
            "workspace",
            "folder",
            "shell",
            "path"
        ]
    );
}

#[test]
fn a_level_means_the_same_everywhere() {
    let rules = file("plugin/hooks/lib/rules.ts");
    let window = file("crates/steward-mac/swift/Browser.swift");
    for level in [Level::Open, Level::Session, Level::Always] {
        let (key, means) = (level.key(), level.means());
        let capital = format!("{}{}", means[..1].to_uppercase(), &means[1..]);
        for (path, text, wanted) in [
            ("rules.ts", &rules, format!("{key}: '{means}'")),
            ("rules.ts", &rules, format!("{key}: '{}'", level.words())),
            (
                "Browser.swift",
                &window,
                format!("\"{key}\": \"{capital}\""),
            ),
            (
                "Browser.swift",
                &window,
                format!("(\"{key}\", \"{}\")", level.title()),
            ),
        ] {
            assert!(text.contains(&wanted), "{path} does not say {wanted}");
        }
    }
}

#[test]
fn the_plugin_has_the_licence_of_the_program() {
    let cargo: toml::Table = file("Cargo.toml").parse().unwrap();
    let plugin: Value = serde_json::from_str(&file("plugin/.claude-plugin/plugin.json")).unwrap();
    assert_eq!(
        plugin["license"].as_str(),
        cargo["workspace"]["package"]["license"].as_str()
    );
}

/// `current_exe` is the path a program was started by. A link to the signed helper would choose what lies beside it.
#[test]
fn the_checking_program_is_started_from_the_protected_folder_only() {
    assert_eq!(
        secret_steward::setup::checker(),
        Path::new(INSTALLED).join("bin/steward-checker")
    );
    for part in ["agent", "cli", "client", "host", "looking", "mac"] {
        let source = file(&format!("crates/secret-steward/src/{part}.rs"));
        for line in source.lines().filter(|l| l.contains("current_exe")) {
            assert!(line.contains("canonicalize"), "{part}.rs: {line}");
        }
    }
}

/// `UnknownSecret` as it is sent: `unknown_secret`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// Every command a person can type in a terminal, with its options: `checker key`, `log` and `--full`.
fn typed(command: &clap::Command, path: &str, out: &mut Vec<String>) {
    for c in command.get_subcommands().filter(|c| !c.is_hide_set()) {
        let path = format!("{path} {}", c.get_name());
        out.push(path.clone());
        let shown = c.get_arguments().filter(|a| !a.is_hide_set());
        out.extend(shown.filter_map(|a| a.get_long().map(|l| format!("--{l}"))));
        typed(c, &path, out);
    }
}

/// The guide is what people and Claude learn the program from: whatever they can type, choose or call must be in it.
#[test]
fn the_guide_shows_every_command_option_level_and_tool() {
    let guide = file("plugin/guide/guide.md");
    let mut missing = Vec::new();
    let mut want = |kind: &str, text: String| {
        if !guide.contains(&text) {
            missing.push(format!("{kind}: {text}"));
        }
    };

    let command = file("plugin/hooks/lib/command.ts");
    let usages: Vec<_> = command
        .split("usage: '")
        .skip(1)
        .filter_map(|l| l.split_once('\'').map(|(u, _)| u))
        .collect();
    assert!(usages.len() >= 15, "{usages:?}");
    for u in usages {
        // A `|` in a table cell is escaped.
        want("command", format!("`{}`", u.replace('|', "\\|")));
    }

    // What the parser takes, listed in `COMMANDS` or not.
    let parser = between(&command, "export function parseCommand", "\n}");
    let verbs: Vec<_> = parser
        .lines()
        .filter_map(|l| l.trim().strip_prefix("case '"))
        .filter_map(|l| l.split_once('\'').map(|(v, _)| v))
        .filter(|v| !v.is_empty())
        .collect();
    assert!(verbs.len() >= 10, "{verbs:?}");
    for v in verbs {
        want("command", format!("/secret {v}"));
    }

    // Every question of the helper, with what its two buttons say.
    let questions = asks::examples();
    assert!(questions.len() >= 20);
    for (_, q) in questions {
        want("option", format!("\"{}\"", q.no));
        want("option", format!("\"{}\"", q.yes));
    }

    let mut terminal = Vec::new();
    typed(
        &secret_steward::cli::commands(),
        "secret-steward",
        &mut terminal,
    );
    assert!(terminal.len() >= 7, "{terminal:?}");
    for text in terminal {
        want("program command", text);
    }

    let (_, levels) = command
        .split_once("export const LEVEL_TYPED: Record<Level, string> = {")
        .unwrap();
    for typed in levels
        .lines()
        .next()
        .unwrap()
        .split('\'')
        .skip(1)
        .step_by(2)
    {
        want("level", format!("| `{typed}` |"));
    }

    let tools: Vec<_> = file("plugin/hooks/lib/text.ts")
        .lines()
        .filter_map(|l| l.trim().strip_prefix("name: '").map(str::to_owned))
        .filter_map(|l| l.split_once("',").map(|(n, _)| n.to_owned()))
        .collect();
    assert!(tools.len() >= 5, "{tools:?}");
    for t in tools {
        want("tool", format!("| `{t}` |"));
    }

    let number = constant;
    want(
        "limit",
        format!(
            "at most {} characters. A **block",
            number("plugin/hooks/lib/rules.ts", "RULE_TEXT_MAX")
        ),
    );
    want(
        "limit",
        format!(
            "At most {} for each secret",
            number("plugin/hooks/lib/rules.ts", "RULES_MAX")
        ),
    );
    want(
        "limit",
        format!(
            "A list of at most {}:",
            number("plugin/hooks/lib/registry.ts", "PROGRAMS_MAX")
        ),
    );
    want(
        "limit",
        format!(
            "description, at most {} characters",
            number("plugin/hooks/lib/describe.ts", "DESCRIPTION_MAX")
        ),
    );
    want(
        "limit",
        format!("At most {} are kept", steward_core::log::ENTRIES_MAX),
    );

    assert!(
        missing.is_empty(),
        "plugin/guide/guide.md does not show:\n{}",
        missing.join("\n")
    );
}

#[test]
fn every_error_code_is_known_everywhere() {
    let source = file("crates/steward-core/src/fail.rs");
    let (_, rest) = source.split_once("pub enum Code {").unwrap();
    let ours: BTreeSet<String> = rest
        .split_once('}')
        .unwrap()
        .0
        .lines()
        .map(|l| snake(l.trim().trim_end_matches(',')))
        .filter(|l| !l.is_empty())
        .collect();
    assert!(ours.len() >= 10, "{ours:?}");

    let helper = file("plugin/hooks/lib/helper.ts");
    for line in [
        "export type ErrorCode = ",
        "const CODES: readonly string[] = ",
    ] {
        let (_, rest) = helper.split_once(line).unwrap();
        let theirs: BTreeSet<String> = rest
            .lines()
            .next()
            .unwrap()
            .split('\'')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect();
        assert_eq!(theirs, ours, "{line}");
    }
    let docs = file("docs/protocol.md");
    for code in ours {
        assert!(
            docs.contains(&format!("| `{code}` |")),
            "protocol.md: {code}"
        );
    }
}
