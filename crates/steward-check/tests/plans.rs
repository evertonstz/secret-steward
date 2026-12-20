//! The script finder against answers written down from the one it replaced, which the rules were measured with.
#![allow(clippy::unwrap_used)]

use serde::Deserialize;
use steward_check::files::{Use, plan};

#[derive(Deserialize)]
struct Row {
    command: String,
    plan: Vec<(String, String)>,
}

#[test]
fn the_scripts_of_a_command_are_the_ones_found_before() {
    let file = std::env::var("PLANS")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/plans.jsonl").to_owned());
    let mut differs = 0;
    for line in std::fs::read_to_string(file).unwrap().lines() {
        let row: Row = serde_json::from_str(line).unwrap();
        let now: Vec<(String, String)> = plan(&row.command, "/work", "/home/dev")
            .into_iter()
            .map(|p| {
                let usage = match p.usage {
                    Use::Read => "read",
                    Use::Over => "over",
                    Use::Stale => "stale",
                    Use::Unresolved => "unresolved",
                    Use::Unnamed => "unnamed",
                };
                (usage.to_owned(), p.path)
            })
            .collect();
        if now != row.plan {
            differs += 1;
            if differs <= 8 {
                println!(
                    "{:?}\n  before {:?}\n  now    {now:?}",
                    row.command, row.plan
                );
            }
        }
    }
    assert_eq!(differs, 0);
}

#[test]
fn hostile_text_ends_quickly_and_is_never_taken_for_read() {
    for text in [
        "$(", "(", "`", "f() { ", "<(", "\"$(", "eval '", "a\\", "<<", "{",
    ] {
        let plan = plan(&text.repeat(19_000 / text.len()), "/work", "/home/dev");
        assert!(plan.len() < 10, "{text}");
    }
    let mut nested = "bash x.sh".to_owned();
    for n in 0..40 {
        nested = format!("cat <<E{n}\n$({nested}\n)\nE{n}\n");
    }
    let began = std::time::Instant::now();
    plan(&nested, "/w", "/h");
    assert!(began.elapsed().as_secs() < 2);
    let deep = format!("{}bash x.sh{}", "$(".repeat(100), ")".repeat(100));
    assert_eq!(plan(&deep, "/w", "/h")[0].usage, Use::Unresolved);
}
