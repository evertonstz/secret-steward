//! The script finder against answers written down from the one it replaced, which the rules were measured with.
#![allow(clippy::unwrap_used)]

use serde::Deserialize;
use steward_check::{
    files::{Use, plan},
    shell::normalise,
};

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
                // A path keeps its `..` now; before, it was taken out as text.
                let path = if p.path.starts_with('/') {
                    normalise(&p.path)
                } else {
                    p.path
                };
                (usage.to_owned(), path)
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
    for doubles in [
        format!("a=aaaaaaaa;{}bash $a.sh", "a=$a$a;".repeat(60)),
        format!("a={};bash {}.sh", "a".repeat(9_000), "$a".repeat(5_000)),
    ] {
        let began = std::time::Instant::now();
        assert_eq!(plan(&doubles, "/w", "/h")[0].usage, Use::Unresolved);
        assert!(began.elapsed().as_secs() < 2);
    }
    let deep = format!("{}bash x.sh{}", "$(".repeat(100), ")".repeat(100));
    assert_eq!(plan(&deep, "/w", "/h")[0].usage, Use::Unresolved);
}

fn paths(command: &str) -> Vec<(Use, String)> {
    plan(command, "/w", "/h")
        .into_iter()
        .map(|p| (p.usage, p.path))
        .collect()
}

/// A checker must never be shown another file than the one that runs.
#[test]
fn a_script_that_may_lie_elsewhere_is_not_taken_for_known() {
    for command in [
        "HOME=/evil; sh ~/x.sh",
        "export HOME=/evil; sh ~/x.sh",
        "HOME=$(pwd); sh $HOME/x.sh",
        "HOME=/evil; cd; sh x.sh",
        "read HOME; sh ~/x.sh",
        "HOME=/evil bash -c 'sh ~/x.sh'",
        "env HOME=/evil bash -c 'sh ~/x.sh'",
        "CDPATH=/evil; cd deep; sh x.sh",
    ] {
        let found = paths(command);
        assert_eq!(found[0].0, Use::Unresolved, "{command}: {found:?}");
        assert!(found.iter().all(|(u, _)| *u != Use::Read), "{command}");
    }
    assert_eq!(paths("sh ~/x.sh"), [(Use::Read, "/h/x.sh".to_owned())]);
    // Where `..` leads is the system's to say: the path is handed on as it was written.
    assert_eq!(
        paths("sh sub/../x.sh"),
        [(Use::Read, "/w/sub/../x.sh".to_owned())]
    );
    assert_eq!(
        paths("cd sub && sh ../x.sh"),
        [(Use::Read, "/w/sub/../x.sh".to_owned())]
    );
    assert_eq!(paths("tee x.sh; sh sub/../x.sh")[0].0, Use::Stale);
}
