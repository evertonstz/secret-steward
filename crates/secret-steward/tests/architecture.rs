//! The layer rules of `architecture.toml`, checked against the real dependency list (D50).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{collections::BTreeSet, fs, path::Path, process::Command};

use serde_json::Value;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn rules() -> toml::Table {
    let file: toml::Table = fs::read_to_string(root().join("architecture.toml"))
        .unwrap()
        .parse()
        .unwrap();
    file["parts"].as_table().unwrap().clone()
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
            if !ours.contains(&used) {
                continue;
            }
            let is_dev = d["kind"] == "dev";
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

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for f in fs::read_dir(dir).unwrap().flatten() {
        let path = f.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push((
                path.display().to_string(),
                fs::read_to_string(&path).unwrap(),
            ));
        }
    }
}

#[test]
fn forbidden_calls_and_unsafe_code_stay_out() {
    for (name, rule) in rules() {
        let mut files = Vec::new();
        sources(&root().join("crates").join(&name).join("src"), &mut files);
        assert_ne!(files, [] as [(std::string::String, std::string::String); 0]);
        let may_be_unsafe = rule.get("unsafe").and_then(toml::Value::as_bool) == Some(true);
        for (file, text) in &files {
            // Code only: a comment or a test may name what is forbidden.
            let code: String = text
                .split("#[cfg(test)]")
                .next()
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .map(|l| format!("{l}\n"))
                .collect();
            for word in set(&rule, "forbidden") {
                assert!(
                    !code.contains(&word),
                    "{file} holds {word}, which architecture.toml forbids in {name}"
                );
            }
            assert!(
                may_be_unsafe || !code.contains("unsafe "),
                "{file} holds unsafe code"
            );
        }
        let manifest =
            fs::read_to_string(root().join("crates").join(&name).join("Cargo.toml")).unwrap();
        assert!(
            may_be_unsafe || manifest.contains("[lints]\nworkspace = true"),
            "{name} does not use the workspace's lints"
        );
    }
}
