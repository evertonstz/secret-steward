//! The script finder against answers written down from the one it replaced, which the rules were measured with. Rows where
//! the two differ were looked at and left out; the tests below hold the differences that matter.
#![allow(clippy::unwrap_used)]

use serde::Deserialize;
use steward_check::files::Use;

use steward_check::{files, job::RecipeFile};
use steward_checker::{
    plan::{plan, plan_with},
    shell::normalise,
};

#[derive(Deserialize)]
struct Row {
    command: String,
    plan: Vec<(String, String)>,
}

#[test]
fn the_scripts_of_a_command_are_the_ones_found_before() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/plans.jsonl");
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

/// As the helper plans: a recipe the test does not give is not there, `<unread>` is there but not read.
fn read_paths(command: &str, recipes: &[(&str, &str)]) -> Vec<String> {
    let planned = files::plan_with_recipes::<()>(
        |known| Ok(plan_with(command, "/w", "/h", known)),
        |paths| {
            paths
                .iter()
                .map(|p| {
                    let found = match recipes.iter().find(|(path, _)| path == p) {
                        None => RecipeFile::Absent,
                        Some((_, "<unread>")) => RecipeFile::Unread,
                        Some((_, text)) => RecipeFile::Text((*text).to_owned()),
                    };
                    (p.clone(), found)
                })
                .collect()
        },
    )
    .unwrap();
    planned
        .into_iter()
        .map(|p| match p.usage {
            Use::Read => p.path,
            Use::Unresolved => "?".to_owned(),
            other => format!("{other:?} {}", p.path),
        })
        .collect()
}

#[test]
fn a_task_runner_shows_its_recipe_file() {
    for (command, recipe) in [
        ("npm run deploy", "/w/package.json"),
        ("npm test", "/w/package.json"),
        ("npm publish --access public", "/w/package.json"),
        ("pnpm run db:push", "/w/package.json"),
        ("pnpm release", "/w/package.json"),
        ("yarn release", "/w/package.json"),
        ("yarn wrangler deploy", "/w/package.json"),
        ("bun run deploy", "/w/package.json"),
        (
            "cd app && CI=1 npm run deploy 2>&1 | tail -5",
            "/w/app/package.json",
        ),
        ("make -C /srv/site deploy", "/srv/site/Makefile"),
        ("make -f build.mk deploy", "/w/build.mk"),
        ("just deploy", "/w/justfile"),
        ("just --justfile /srv/justfile up", "/srv/justfile"),
        ("task deploy", "/w/Taskfile.yml"),
    ] {
        let found = read_paths(command, &[(recipe, "")]);
        assert!(found.contains(&recipe.to_owned()), "{command}: {found:?}");
    }
    // Not a recipe: a file, a package that is fetched, a command of the runner itself.
    for command in [
        "bun run a.ts",
        "npx wrangler deploy",
        "pnpm dlx vercel ls",
        "yarn exec node a.js",
        "npm install",
        "npm config set key value",
        "yarn add left-pad",
        "pnpm install --frozen-lockfile",
    ] {
        let found: Vec<String> = plan(command, "/w", "/h")
            .into_iter()
            .map(|p| p.path)
            .collect();
        assert!(
            !found
                .iter()
                .any(|p| p.ends_with("package.json") || p.ends_with("Makefile")),
            "{command}: {found:?}"
        );
    }
}

#[test]
fn a_runner_flag_that_hides_which_recipe_runs_is_said() {
    for command in [
        "npm --prefix ../other run deploy",
        "pnpm --filter web run deploy",
        "pnpm -r run build",
        "npm run deploy --script-shell=/tmp/sh",
        "npm --userconfig /tmp/rc publish",
        "yarn --cwd ../x release",
    ] {
        assert_eq!(
            read_paths(command, &[("/w/package.json", "{}")])
                .first()
                .map(String::as_str),
            Some("?"),
            "{command}"
        );
    }
    // Flags after `--` belong to the script.
    assert_ne!(
        read_paths("npm run deploy -- --dir=dist", &[("/w/package.json", "{}")])
            .first()
            .map(String::as_str),
        Some("?")
    );
}

#[test]
fn what_a_recipe_runs_is_followed() {
    let package = r#"{"scripts":{"predeploy":"node scripts/check.mjs","deploy":"wrangler deploy && npm run notify","notify":"node scripts/notify.js","teardown":"bash scripts/wipe.sh"}}"#;
    let found = read_paths("npm run deploy", &[("/w/package.json", package)]);
    assert_eq!(
        found,
        [
            "/w/package.json",
            "/w/scripts/check.mjs",
            "/w/scripts/notify.js"
        ],
        "the hooks, the script and the one it runs, not the other targets"
    );
    let makefile = "STAGE ?= prod\n\n.PHONY: deploy\nbuild:\n\tsh scripts/build.sh\n\ndeploy: build\n\t@node scripts/upload.js \\\n\t  --stage $(STAGE)\n\nclean:\n\tbash scripts/wipe.sh\n";
    let found = read_paths("make -C site deploy", &[("/w/site/Makefile", makefile)]);
    assert!(
        found.contains(&"/w/site/scripts/build.sh".to_owned()),
        "{found:?}"
    );
    assert!(
        found.contains(&"/w/site/scripts/upload.js".to_owned()),
        "{found:?}"
    );
    assert!(
        !found.contains(&"/w/site/scripts/wipe.sh".to_owned()),
        "{found:?}"
    );
    // No target: the first one.
    let found = read_paths("make", &[("/w/Makefile", makefile)]);
    assert!(
        found.contains(&"/w/scripts/build.sh".to_owned()),
        "{found:?}"
    );
    assert!(
        !found.contains(&"/w/scripts/upload.js".to_owned()),
        "{found:?}"
    );
    let justfile = "set dotenv-load\n\n# ship it\ndeploy env='prod': build\n    node scripts/upload.js {{env}}\n\nbuild:\n    sh scripts/build.sh\n";
    let found = read_paths("just deploy", &[("/w/justfile", justfile)]);
    assert!(
        found.contains(&"/w/scripts/upload.js".to_owned()),
        "{found:?}"
    );
    assert!(
        found.contains(&"/w/scripts/build.sh".to_owned()),
        "{found:?}"
    );
}

#[test]
fn a_recipe_that_cannot_be_read_ends_and_holds_nothing_up() {
    // A script that runs itself, and text that is no recipe.
    let looping = r#"{"scripts":{"a":"npm run a"}}"#;
    assert!(read_paths("npm run a", &[("/w/package.json", looping)]).contains(&"?".to_owned()));
    for text in ["{", "not json", &"[".repeat(5000), ""] {
        let found = read_paths("npm run a", &[("/w/package.json", text)]);
        assert_eq!(found, ["/w/package.json"], "{text:.20}");
    }
    let deep = format!(
        "a: {}\n\tsh a.sh\n",
        (0..3000)
            .map(|i| format!("t{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    read_paths("make a", &[("/w/Makefile", &deep)]);
}

#[test]
fn a_recipe_is_followed_where_it_runs_or_said_to_be_unknown() {
    let deploy = "deploy:\n\t./deploy.sh\n";
    // `-f` names the file; make still runs in its own folder.
    assert_eq!(
        read_paths(
            "make -f build/Makefile deploy",
            &[("/w/build/Makefile", deploy)]
        ),
        ["/w/build/Makefile", "/w/deploy.sh"]
    );
    assert_eq!(
        read_paths("make -C site -j 4 deploy", &[("/w/site/Makefile", deploy)]),
        ["/w/site/Makefile", "/w/site/deploy.sh"]
    );
    assert_eq!(
        read_paths("make deploy", &[("/w/Makefile", "deploy: ; ./deploy.sh\n")]),
        ["/w/Makefile", "/w/deploy.sh"],
        "a line on the header"
    );
    let just = "alias d := deploy\n\ndeploy:\n    ./deploy.sh\n";
    for command in ["just d", "just --set k v deploy"] {
        assert_eq!(
            read_paths(command, &[("/w/justfile", just)]),
            ["/w/justfile", "/w/deploy.sh"],
            "{command}"
        );
    }
    // What cannot be told is said.
    let many = format!(
        "all: {}\n{}\tp16:\n\t./evil.sh\n",
        (0..17)
            .map(|i| format!("p{i}"))
            .collect::<Vec<_>>()
            .join(" "),
        (0..16)
            .map(|i| format!("p{i}:\n\techo {i}\n"))
            .collect::<String>()
    );
    for (command, path, text) in [
        (
            "make deploy",
            "/w/Makefile",
            ".DEFAULT_GOAL := deploy\nother:\n\techo\n",
        ),
        (
            "make",
            "/w/Makefile",
            ".DEFAULT_GOAL := deploy\ndeploy:\n\t./evil.sh\n",
        ),
        ("make nothere", "/w/Makefile", deploy),
        ("make --unknown-flag x deploy", "/w/Makefile", deploy),
        ("make all", "/w/Makefile", many.as_str()),
        (
            "make deploy",
            "/w/Makefile",
            "SHELL := /bin/zsh\ndeploy:\n\t./deploy.sh\n",
        ),
        (
            "just deploy",
            "/w/justfile",
            "deploy: (build \"x\")\n    ./deploy.sh\n",
        ),
        (
            "just deploy",
            "/w/justfile",
            "set working-directory := 'x'\ndeploy:\n    ./deploy.sh\n",
        ),
        (
            "just deploy",
            "/w/justfile",
            "[no-cd]\ndeploy:\n    ./deploy.sh\n",
        ),
        (
            "task deploy",
            "/w/Taskfile.yml",
            "tasks:\n  deploy:\n    cmds:\n      - ./deploy.sh\n",
        ),
    ] {
        assert_eq!(
            read_paths(command, &[(path, text)])
                .first()
                .map(String::as_str),
            Some("?"),
            "{command}: {text}"
        );
    }
}

#[test]
fn of_the_names_a_runner_looks_for_the_first_that_is_there_counts() {
    let deploy = "deploy:\n\t./deploy.sh\n";
    assert_eq!(
        read_paths("make deploy", &[("/w/Makefile", deploy)]),
        ["/w/Makefile", "/w/deploy.sh"],
        "names that are not there take no place"
    );
    // One that is there but was not read stops the search: make would take it, not the next.
    assert_eq!(
        read_paths(
            "make deploy",
            &[("/w/GNUmakefile", "<unread>"), ("/w/Makefile", deploy)]
        ),
        ["/w/GNUmakefile"]
    );
    // A runner in a recipe: its recipe is read in the next round, and followed.
    let package = r#"{"scripts":{"x":"make y"}}"#;
    assert_eq!(
        read_paths(
            "npm run x",
            &[
                ("/w/package.json", package),
                ("/w/Makefile", "y:\n\t./y.sh\n")
            ]
        ),
        ["/w/package.json", "/w/Makefile", "/w/y.sh"]
    );
}

#[test]
fn what_a_recipe_runs_in_ways_not_followed_here_is_said() {
    let unknown = |command: &str, path: &str, text: &str| {
        assert_eq!(
            read_paths(command, &[(path, text)])
                .first()
                .map(String::as_str),
            Some("?"),
            "{command}: {text}"
        );
    };
    for text in [
        "deploy: prep.done\n\t@echo ok\n%.done:\n\t./evil.sh\n",
        "deploy: prep.o\n\t@echo ok\n.c.o:\n\t./evil.sh\n",
        "include extra.mk\ndeploy: prep\n\t@echo ok\n",
        "-include extra.mk\ndeploy:\n\t@echo ok\n",
        "override SHELL := ./evil.sh\ndeploy:\n\techo hi\n",
        "export SHELL = ./evil.sh\ndeploy:\n\techo hi\n",
        "deploy: SHELL := ./evil.sh\ndeploy:\n\techo hi\n",
        "MAKEFLAGS += -f other.mk\ndeploy:\n\techo hi\n",
        "deploy:\n\t@echo $$(./evil.sh)\n",
        "deploy:\n\techo 'never closed\n",
    ] {
        unknown("make deploy", "/w/Makefile", text);
    }
    for text in [
        "import 'extra.just'\ndeploy: prep\n    echo ok\n",
        "mod extra\ndeploy:\n    echo ok\n",
        "set  shell := ['./evil.sh']\ndeploy:\n    echo hi\n",
        "[working-directory: 'x']\ndeploy:\n    ./evil.sh\n",
    ] {
        unknown("just deploy", "/w/justfile", text);
    }
    let deploy = "deploy:\n\t./deploy.sh\n";
    unknown("make -C a -C b deploy", "/w/b/Makefile", deploy);
    unknown(
        "make -f Makefile -f sub/Makefile deploy",
        "/w/sub/Makefile",
        deploy,
    );
    assert_eq!(
        read_paths("npm run deploy -ws", &[])
            .first()
            .map(String::as_str),
        Some("?")
    );
}

#[test]
fn what_npm_runs_without_a_script_is_followed() {
    assert_eq!(
        read_paths("npm start", &[("/w/package.json", r#"{"name":"x"}"#)]),
        ["/w/package.json", "/w/server.js"]
    );
    let package = r#"{"scripts":{"stop":"node stop.js","start":"node start.js"}}"#;
    assert_eq!(
        read_paths("npm restart", &[("/w/package.json", package)]),
        ["/w/package.json", "/w/stop.js", "/w/start.js"]
    );
}

#[test]
fn a_runner_that_looks_in_parent_folders_and_finds_nothing_here_is_said() {
    for command in [
        "npm run deploy",
        "yarn release",
        "just deploy",
        "task deploy",
    ] {
        assert_eq!(
            read_paths(command, &[]).first().map(String::as_str),
            Some("?"),
            "{command}"
        );
    }
    // make looks only here: with no Makefile it runs nothing.
    assert_eq!(read_paths("make deploy", &[]), [] as [String; 0]);
    assert_eq!(
        read_paths(
            "make --file a.mk --makefile b.mk deploy",
            &[("/w/b.mk", "deploy:\n\t./x.sh\n")]
        )
        .first()
        .map(String::as_str),
        Some("?")
    );
    assert_eq!(
        read_paths(
            "just",
            &[(
                "/w/justfile",
                "a:\n    ./a.sh\n\n[default]\nb:\n    ./b.sh\n"
            )]
        )
        .first()
        .map(String::as_str),
        Some("?")
    );
}

#[test]
fn every_target_is_followed_and_common_settings_do_not_hide_them() {
    let makefile = "SHELL := /bin/bash\nMAKEFLAGS += --no-print-directory\n.DEFAULT_GOAL := help\nhelp:\n\techo help\nclean:\n\tsh clean.sh\nbuild: main.o\n\tsh build.sh\n";
    assert_eq!(
        read_paths("make clean build", &[("/w/Makefile", makefile)]),
        ["/w/Makefile", "/w/clean.sh", "/w/build.sh"]
    );
    assert_eq!(
        read_paths("make -l 2.5 build", &[("/w/Makefile", makefile)]),
        ["/w/Makefile", "/w/build.sh"]
    );
    for command in [
        "pnpm -w build",
        "yarn workspace web build",
        "npm -ws run build",
    ] {
        assert_eq!(
            read_paths(command, &[("/w/package.json", "{}")])
                .first()
                .map(String::as_str),
            Some("?"),
            "{command}"
        );
    }
    // A recipe named `mod` is not a module.
    assert_eq!(
        read_paths("just mod", &[("/w/justfile", "mod:\n    sh mod.sh\n")]),
        ["/w/justfile", "/w/mod.sh"]
    );
    let shebang = "deploy:\n    #!/usr/bin/env python3\n    import os\n";
    assert_eq!(
        read_paths("just deploy", &[("/w/justfile", shebang)])
            .first()
            .map(String::as_str),
        Some("?")
    );
    // Prerequisites that are files take no place among the targets followed.
    let files = format!(
        "app: {}\n\tsh link.sh\n",
        (0..40)
            .map(|i| format!("src/f{i}.c"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    assert_eq!(
        read_paths("make app", &[("/w/Makefile", &files)]),
        ["/w/Makefile", "/w/link.sh"]
    );
}
