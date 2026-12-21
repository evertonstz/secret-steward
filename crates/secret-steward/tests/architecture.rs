//! The rules of `architecture.toml`, checked against the real dependency list and the sources (D50, D68).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, fs, path::Path, process::Command};

use serde_json::Value;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn toml_file(path: &str) -> toml::Table {
    let text = fs::read_to_string(root().join(path)).unwrap();
    text.parse().unwrap()
}

fn rules() -> toml::Table {
    toml_file("architecture.toml")["parts"]
        .as_table()
        .unwrap()
        .clone()
}

fn set(rule: &toml::Value, key: &str) -> BTreeSet<String> {
    rule.get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn packages() -> Vec<Value> {
    let out = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice::<Value>(&out.stdout).unwrap()["packages"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn every_part_uses_only_what_it_may() {
    let rules = rules();
    let packages = packages();
    let ours: BTreeSet<String> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        ours,
        rules.keys().cloned().collect(),
        "architecture.toml lists other parts than the workspace has"
    );
    let hidden: BTreeSet<&String> = rules
        .iter()
        .filter(|(_, r)| r.get("shipped").and_then(toml::Value::as_bool) == Some(false))
        .map(|(n, _)| n)
        .collect();
    for p in &packages {
        let name = p["name"].as_str().unwrap();
        for d in p["dependencies"].as_array().unwrap() {
            let used = d["name"].as_str().unwrap().to_owned();
            let is_dev = d["kind"] == "dev";
            if !ours.contains(&used) {
                assert!(
                    is_dev || set(&rules[name], "external").contains(&used),
                    "{name} may not use {used}: `external` in architecture.toml does not list it"
                );
                continue;
            }
            let may = set(&rules[name], if is_dev { "dev" } else { "uses" });
            assert!(
                may.contains(&used) || (is_dev && set(&rules[name], "uses").contains(&used)),
                "{name} may not use {used} (architecture.toml)"
            );
            assert!(
                is_dev || !hidden.contains(&used),
                "{name} ships {used}, which is only for tests"
            );
        }
        // A build script is code that no check below reads. Only the Swift half needs one.
        let has_script = p["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["kind"][0] == "custom-build");
        assert!(
            !has_script || name == "steward-mac",
            "{name} may not have a build script"
        );
    }
}

fn sources(dir: &Path, extension: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for f in fs::read_dir(dir).unwrap().flatten() {
        let path = f.path();
        if path.is_dir() {
            out.extend(sources(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            let text = fs::read_to_string(&path).unwrap();
            out.push((path.display().to_string(), text));
        }
    }
    out
}

/// The shipped code: no comments, and not the test module, which may name what is forbidden. `Err`: something follows the
/// test module, where nobody would look for it.
fn shipped(text: &str) -> Result<String, &'static str> {
    let is_test_module =
        |l: &str| l == "mod tests {" || l == "pub(crate) mod tests {" || l == "pub mod tests {";
    let mut out = String::new();
    let (mut before, mut is_test, mut is_over) = ("", false, false);
    for line in text.lines() {
        if is_over && !line.trim().is_empty() {
            return Err("holds code after its test module");
        }
        if is_test {
            is_over |= line == "}";
        } else if is_test_module(line) && before.starts_with("#[cfg(") {
            is_test = true;
        } else if !line.trim_start().starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
        before = line;
    }
    Ok(out)
}

/// Every module of the standard library a text names: `std::fs`, and `fs` in `use std::{io, fs}`.
fn std_modules(code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for library in ["std::", "core::", "alloc::"] {
        for (at, _) in code.match_indices(library) {
            if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = &code[at + library.len()..];
            let mut names = vec![String::new()];
            let mut depth = 0;
            for c in rest.chars() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    ',' if depth == 1 => names.push(String::new()),
                    c if depth <= 1 => names.last_mut().unwrap().push(c),
                    _ => {}
                }
                if depth == 0 && !(c.is_alphanumeric() || c == '_') {
                    break;
                }
            }
            out.extend(names.iter().filter_map(|n| {
                let name = n.trim().split(|c: char| !(c.is_alphanumeric() || c == '_'));
                name.map(str::to_owned).find(|n| !n.is_empty())
            }));
        }
    }
    out
}

#[test]
fn the_checks_themselves_see_what_they_look_for() {
    let names = |code: &str| std_modules(code).into_iter().collect::<Vec<_>>();
    assert_eq!(
        names("use std::{\n    collections::{HashMap, HashSet},\n    fs,\n    env::{self},\n};"),
        ["collections", "env", "fs"]
    );
    assert_eq!(names("::std::net::TcpStream"), ["net"]);
    assert_eq!(names("core::time::Duration; steward_core::plain"), ["time"]);
    let text = "a\n// b\n#[cfg(test)]\nuse x;\nc\n#[cfg(test)]\nmod tests {\n    d\n}\n";
    assert_eq!(
        shipped(text).unwrap(),
        "a\n#[cfg(test)]\nuse x;\nc\n#[cfg(test)]\n"
    );
    assert!(shipped("#[cfg(test)]\nmod tests {\n}\n\nfn hidden() {}\n").is_err());
    let exists = as_a_path(".exists()").unwrap();
    assert!(names_it("p.is_some_and(Path::exists)", &exists));
    assert!(!names_it("Item::exists_in(x)", &exists));
    assert_eq!(as_a_path("println!"), None);
    let code = "struct Q { }\nimpl Q { }\nfn a() -> Q { m::Q { x } }\nlet r = RuleQ { };";
    assert_eq!(built(code, "Q"), 1);
}

/// The other way to write a forbidden method: `Path::exists` for `.exists()`.
fn as_a_path(word: &str) -> Option<String> {
    let name = word.strip_prefix('.')?.strip_suffix("()")?;
    Some(format!("::{name}"))
}

/// Whether a text names `word` and not only a longer name that begins with it.
fn names_it(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(at, _)| {
        !code[at + word.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
    })
}

/// What would hide code from this test: another name for the standard library, and code kept outside `src/`.
const HIDES: [&str; 5] = [
    "use std as ",
    "use core as ",
    "extern crate ",
    "#[path",
    "include!(",
];

/// The files of the program that write to a terminal. The agent has none, and what it prints could hold a value.
const PRINTS: [&str; 3] = ["cli.rs", "main.rs", "setup.rs"];

#[test]
fn only_what_runs_in_a_terminal_prints() {
    for (file, text) in sources(&root().join("crates/secret-steward/src"), "rs") {
        if PRINTS.iter().any(|f| file.ends_with(&format!("/{f}"))) {
            continue;
        }
        let code = shipped(&text).unwrap();
        for word in ["print!(", "println!(", "stderr()", "stdout()"] {
            assert!(
                !code.contains(word),
                "{file} holds {word}: only {PRINTS:?} write to a terminal"
            );
        }
    }
}

/// How often a text builds a `name { .. }`, apart from its declaration, its `impl` blocks and return types.
fn built(code: &str, name: &str) -> usize {
    let text = format!("{name} {{");
    code.match_indices(&text)
        .filter(|(at, _)| {
            let before = &code[..*at];
            !before.ends_with(|c: char| c.is_alphanumeric() || c == '_')
                && !["struct ", "impl ", "-> ", "&", " for "]
                    .iter()
                    .any(|b| before.ends_with(b))
        })
        .count()
}

/// Every question is written in `asks.rs`, where the shared tests and the guide's test find it.
#[test]
fn every_question_is_in_asks() {
    for name in rules().keys() {
        for (file, text) in sources(&root().join("crates").join(name).join("src"), "rs") {
            if file.ends_with("steward-core/src/asks.rs") {
                continue;
            }
            assert_eq!(
                built(&shipped(&text).unwrap(), "Question"),
                0,
                "{file} builds a question: write it in asks.rs (docs/questions.md)"
            );
        }
    }
    let text = fs::read_to_string(root().join("crates/steward-core/src/asks.rs")).unwrap();
    let code = shipped(&text).unwrap();
    let (_, examples) = code.split_once("pub fn examples()").unwrap();
    let mut seen = 0;
    for part in code.split("\npub fn ").skip(1) {
        let (name, rest) = part.split_once('(').unwrap();
        let head = rest.split_once('{').unwrap().0;
        // `Question`, `Option<Question>` or the same with a path.
        let gives_one = head
            .split_once("->")
            .is_some_and(|(_, out)| names_it(out, "Question"));
        if name == "examples" || !gives_one {
            continue;
        }
        seen += 1;
        assert!(
            examples.contains(&format!("{name}(")),
            "the question `{name}` is not in examples(), so no test looks at it"
        );
    }
    assert!(seen >= 10, "{seen}");
}

#[test]
fn every_part_names_only_what_it_may() {
    for (name, rule) in rules() {
        let files = sources(&root().join("crates").join(&name).join("src"), "rs");
        assert!(!files.is_empty(), "{name} has no sources");
        let allowed = set(&rule, "std");
        for (file, text) in &files {
            let code = shipped(text).unwrap_or_else(|why| panic!("{file} {why}"));
            for word in set(&rule, "forbidden") {
                assert!(
                    !code.contains(&word),
                    "{file} holds {word}, which architecture.toml forbids in {name}"
                );
                assert!(
                    !as_a_path(&word).is_some_and(|path| names_it(&code, &path)),
                    "{file} names the function of {word}, which architecture.toml forbids in {name}"
                );
            }
            for word in HIDES {
                assert!(
                    !code.contains(word),
                    "{file} holds {word}, which hides code from this test"
                );
            }
            for module in std_modules(&code) {
                assert!(
                    allowed.is_empty() || allowed.contains(&module),
                    "{file} uses std::{module}, which architecture.toml does not list for {name}"
                );
            }
            // Only the core turns an answer into permission.
            let is_shipped = rule.get("shipped").and_then(toml::Value::as_bool) != Some(false);
            assert!(
                name == "steward-core" || !is_shipped || !code.contains("Desk"),
                "{file} names the desk, where approvals are made"
            );
        }
    }
}

/// The compiler enforces the lints. This checks that every part has them: unsafe code is forbidden by the workspace's
/// table, and the one part that needs it has the rest of that table as its own.
#[test]
fn every_part_has_the_workspaces_lints() {
    let workspace = toml_file("Cargo.toml")["workspace"]["lints"].clone();
    assert_eq!(workspace["rust"]["unsafe_code"].as_str(), Some("forbid"));
    for (name, rule) in rules() {
        let own = toml_file(&format!("crates/{name}/Cargo.toml"))["lints"].clone();
        if rule.get("unsafe").and_then(toml::Value::as_bool) != Some(true) {
            assert_eq!(
                own.get("workspace").and_then(toml::Value::as_bool),
                Some(true),
                "{name} does not use the workspace's lints"
            );
            continue;
        }
        for group in ["rust", "clippy"] {
            for (lint, level) in workspace[group].as_table().unwrap() {
                assert!(
                    lint == "unsafe_code" || own[group].get(lint) == Some(level),
                    "{name} has another level for {lint} than the workspace"
                );
            }
        }
    }
}

/// A doc test cannot tell "private" from "a field is missing in the example", so the fields are read here.
#[test]
fn an_approval_has_no_public_field() {
    let text = fs::read_to_string(root().join("crates/steward-core/src/approval.rs")).unwrap();
    let (_, rest) = text.split_once("pub struct Approval {").unwrap();
    let (fields, _) = rest.split_once('}').unwrap();
    assert!(!fields.contains("pub"), "{fields}");
}

/// Private fields do not stop a public function of the core, or a derive, from handing one out.
#[test]
fn an_approval_is_made_in_one_place() {
    let text = fs::read_to_string(root().join("crates/steward-core/src/approval.rs")).unwrap();
    let code = shipped(&text).unwrap();
    // `Consent`: in `check`, and after a lock has proven a yes.
    for (name, places) in [("Approval", 1), ("Consent", 2)] {
        assert_eq!(
            built(&code, name),
            places,
            "{name} is made in another place than Desk::check"
        );
        let (before, _) = code.split_once(&format!("pub struct {name} {{")).unwrap();
        let attributes = before.rsplit("\n\n").next().unwrap();
        assert!(
            attributes.contains("#[derive(Debug)]") && attributes.matches("derive").count() == 1,
            "{name} may derive Debug and nothing else: {attributes}"
        );
        assert!(
            !code.contains(&format!(" for {name}")),
            "{name} has a trait of its own"
        );
        for part in code.split(&format!("\nimpl {name} {{")).skip(1) {
            let body = part.split_once("\n}").unwrap().0;
            assert!(!body.contains("Self"), "a function of {name} makes one");
        }
    }
}

#[test]
fn the_swift_half_prints_nothing_and_asks_nobody_else() {
    let file = toml_file("architecture.toml");
    let rule = &file["swift"];
    let files = sources(&root().join("crates/steward-mac/swift"), "swift");
    assert!(files.len() > 5);
    for (file, text) in files {
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .map(|l| format!("{l}\n"))
            .collect();
        for word in set(rule, "forbidden") {
            assert!(
                !code.contains(&word),
                "{file} holds {word}, which architecture.toml forbids"
            );
        }
        for (word, only) in rule["only"].as_table().unwrap() {
            let may = only
                .as_array()
                .unwrap()
                .iter()
                .any(|f| file.ends_with(&format!("/{}", f.as_str().unwrap())));
            assert!(may || !code.contains(word), "{file} may not use {word}");
        }
        for (at, _) in code.match_indices("@_cdecl(\"") {
            assert!(
                code[at..].starts_with("@_cdecl(\"ss_"),
                "{file}: the name of a function for Rust starts with ss_"
            );
        }
    }
}
