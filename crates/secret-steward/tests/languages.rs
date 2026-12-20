//! What the program and the plugin both say, in Rust and in TypeScript, must be the same: no compiler sees both (D68).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, fs, path::Path};

use secret_steward::{setup::INSTALLED, wire::PROTOCOL};
use steward_core::{asks, policy};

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
        ("registry", "PROGRAM_LENGTH_MAX", policy::PROGRAM_MAX),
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
        .lines()
        .filter_map(|l| l.trim().strip_prefix("{ usage: '"))
        .filter_map(|l| l.split_once('\'').map(|(u, _)| u))
        .collect();
    assert!(usages.len() >= 15, "{usages:?}");
    for u in usages {
        // A `|` in a table cell is escaped.
        want("command", format!("`{}`", u.replace('|', "\\|")));
    }

    // Every question of the helper, with what its two buttons say.
    let questions = asks::examples();
    assert!(questions.len() >= 20);
    for (_, q) in questions {
        want("option", format!("\"{}\"", q.no));
        want("option", format!("\"{}\"", q.yes));
    }

    let mut cli = secret_steward::cli::commands();
    for c in cli.get_subcommands_mut().filter(|c| !c.is_hide_set()) {
        want(
            "program command",
            format!("secret-steward {}", c.get_name()),
        );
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
