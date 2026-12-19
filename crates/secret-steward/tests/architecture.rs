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
