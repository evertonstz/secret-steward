//! The script finder against answers written down from the one it replaced, which the rules were measured with. Rows where
//! the two differ were looked at and left out; the tests below hold the differences that matter.
#![allow(clippy::unwrap_used)]

use serde::Deserialize;
use steward_check::files::Use;
use steward_checker::{plan::plan, shell::normalise};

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
    // Not here: `(` that never close. The parser takes twice as long for each one (brush-parser 0.5.0), which is why it runs
    // in a program that the helper can end (`a_command_that_nobody_can_read_is_said_and_holds_nothing_up`).
    for text in [
        "$(", "`", "f() { ", "<(", "\"$(", "eval '", "a\\", "<<", "{",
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

/// A window says "Not read" for each of these. Where there is no script, that is a false alarm.
#[test]
fn a_test_and_the_patterns_of_a_case_are_no_scripts() {
    for command in [
        "[ -n \"$X\" ] && echo a",
        "[[ -n $X ]] && echo a",
        "if [ -n \"$X\" ]; then echo a; fi",
        "for v in A B; do [ -n \"${!v}\" ] && echo a; done",
        "case \"$X\" in sk_*) echo a;; t_*|u_?) echo b;; *) echo c;; esac",
        "case $X in\n  a*|b*) echo a\n  ;;\n  *)\n  echo b\n  ;;\nesac",
        "case $X in esac; echo a",
    ] {
        assert_eq!(paths(command), [], "{command}");
    }
    for command in ["[ab]x.sh", "[ -f x ] && sh $Y", "$X run"] {
        assert_ne!(paths(command), [], "{command}");
    }
    // What a case runs still counts, and so does what comes after it.
    for command in [
        "case $X in a*) sh x.sh;; esac",
        "case $X in a) echo;; b*|c) sh x.sh;; esac",
        "case $X in a) echo;; esac; sh x.sh",
        "case $X in a) (cd /w; sh x.sh);; esac",
        "case $(sh x.sh) in a) echo;; esac",
        "(case $X in a) echo;; esac; sh x.sh)",
        "[[ $(sh x.sh) = a ]]",
        "echo $(( $(sh x.sh) + 1 ))",
        "echo ${X:-$(sh x.sh)}",
    ] {
        assert_eq!(
            paths(command),
            [(Use::Read, "/w/x.sh".to_owned())],
            "{command}"
        );
    }
}

/// What ran before is known only where it surely ran.
#[test]
fn a_folder_that_may_have_changed_is_not_known() {
    for command in [
        "cd sub || sh x.sh",
        "true && cd sub; sh x.sh",
        "if a; then cd sub; fi; sh x.sh",
        "case $X in a) cd sub;; esac; sh x.sh",
        "echo | cd sub; sh x.sh",
        "for i in 1 2; do sh x.sh; cd sub; done",
        "while a; do sh x.sh; cd sub; done",
    ] {
        assert_eq!(
            paths(command)[0].0,
            Use::Unresolved,
            "{command}: {:?}",
            paths(command)
        );
    }
    for command in [
        "cd sub || exit 1; sh x.sh",
        "cd sub && sh x.sh",
        "cd sub; a || b; sh x.sh",
        "for i in 1 2; do (cd sub; sh x.sh); done",
        "{ cd sub; }; sh x.sh",
        "(cd /); cd sub & cd sub; sh x.sh",
    ] {
        assert_eq!(
            paths(command),
            [(Use::Read, "/w/sub/x.sh".to_owned())],
            "{command}"
        );
    }
}

/// Text that the parser cannot read is said, never skipped.
#[test]
fn what_zsh_runs_through_its_own_words_is_found_or_not_read() {
    // zsh runs these, bash reads them as plain words (found by the security review of 2026-12-21).
    for command in [
        "builtin . ./evil.sh",
        "builtin source ./evil.sh",
        "noglob . ./evil.sh",
        "nocorrect source ./evil.sh",
        "- . ./evil.sh",
        "repeat 1 . ./evil.sh",
    ] {
        assert_eq!(
            paths(command),
            [(Use::Read, "/w/evil.sh".to_owned())],
            "{command}"
        );
    }
    for command in [
        "echo ${(e):-'$(. ./evil.sh)'}",
        "ls *(e:'. ./evil.sh':)",
        "ls *(.)",
    ] {
        assert_eq!(
            paths(command).first().map(|p| p.0),
            Some(Use::Unresolved),
            "{command}"
        );
    }
}

#[test]
fn text_that_cannot_be_read_counts_as_not_read() {
    for command in ["if", "echo 'a", "sh x.sh; )", "a=$(", "echo \0"] {
        assert_eq!(paths(command)[0].0, Use::Unresolved, "{command}");
    }
}
