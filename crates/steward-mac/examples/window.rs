//! Shows the real windows with made-up content, and runs nothing. Opens a made-up key with each touch.
//!
//! Without a name: a risky command that takes a click, a command that takes a touch, a long one that has to be read to
//! its end, a new secret, a change, and one to leave alone for a minute. With a name from `asks::examples`: that one.
//! `--list` prints the names.
#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::panic)]

#[cfg(target_os = "macos")]
fn main() {
    use steward_core::{
        Secret,
        approval::{Desk, Given},
        asks,
        model::Level,
        plug::{Approver as _, Lock as _},
        question::{Finding, Question, Tone},
    };
    use steward_mac::{EnclaveLock, MacWindow, run_windows};

    extern "C" fn locked() {
        println!("the screen locked");
    }

    fn named(name: &str) -> Question {
        let found = asks::examples().into_iter().find(|(n, _)| *n == name);
        found.unwrap_or_else(|| panic!("no example named {name}")).1
    }

    let wanted = std::env::args().nth(1);
    if wanted.as_deref() == Some("--list") {
        for (name, _) in asks::examples() {
            println!("{name}");
        }
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let sealed = EnclaveLock
            .seal(&Secret::new(b"a made-up key".to_vec()))
            .unwrap();
        let ask = |what: &str, question: Question, more: usize| {
            let mut desk = Desk::default();
            let request = desk.issue(question, [0; 16], 0).unwrap();
            let answer = MacWindow.ask(&request, more);
            match desk.check(&request, answer, 1) {
                Ok((given, filled)) => {
                    let by = match given {
                        Given::Click(_) => "a click".to_owned(),
                        Given::Lock(approval) => {
                            let key = EnclaveLock.open(&sealed, approval);
                            let opened = key.is_ok_and(|k| k.expose() == b"a made-up key");
                            format!("a touch, the lock opened: {opened}")
                        }
                    };
                    let typed = filled.value.map_or(0, |v| v.expose().len());
                    println!(
                        "{what}: yes, by {by}; picked {:?}, ticked {:?}, {typed} characters typed",
                        filled.picks, filled.ticks
                    );
                }
                Err(e) => println!("{what}: {e}"),
            }
            // A look at the screen shows where the focus went while this program still runs.
            std::thread::sleep(std::time::Duration::from_secs(1));
        };
        if let Some(name) = wanted {
            ask(&name, named(&name), 0);
            std::process::exit(0);
        }
        let findings = [
            Finding {
                tone: Tone::Bad,
                label: "May break a rule".into(),
                text: String::new(),
            },
            Finding {
                tone: Tone::Bad,
                label: "1 ask".into(),
                text: "Reboot, suspend or power off needs my OK. Reading their status is fine."
                    .into(),
            },
            Finding {
                tone: Tone::Note,
                label: "Not read".into(),
                text: "demo-sudo: its name has no ending such as .sh".into(),
            },
        ];
        let many: String = (1..=70)
            .map(|n| format!("select count(*) from calls where day = {n};\n"))
            .collect();
        let long = format!("psql \"$DEMO_DATABASE_URL_x7k2p9\" <<'SQL'\n{many}SQL");
        let facts = |command, level, is_open| asks::RunFacts {
            secret: "DEMO_DATABASE_URL_x7k2p9",
            level,
            is_open,
            program: "/bin/zsh",
            folder: "/Users/me/project",
            asked_by: "Claude Code session 1",
            is_claude: true,
            command,
            findings: &[],
            does: Some("Restarts the demo machine through a script."),
        };
        let risky = asks::run(&asks::RunFacts {
            findings: &findings,
            ..facts(
                "DEMO=\"$DEMO_DATABASE_URL_x7k2p9\" ./scripts/demo-sudo 'reboot'",
                Level::Open,
                true,
            )
        });
        ask("risky", risky, 2);
        ask(
            "touch",
            asks::run(&facts(
                "psql \"$DEMO_DATABASE_URL_x7k2p9\" -c \"select count(*)\n  from calls\"",
                Level::Always,
                false,
            )),
            0,
        );
        ask("long", asks::run(&facts(&long, Level::Session, false)), 0);
        ask("new secret", named("new secret"), 0);
        ask("any program", named("any program"), 0);
        ask("leave this one alone", named("describe"), 0);
        std::process::exit(0);
    });
    run_windows(locked);
}

#[cfg(not(target_os = "macos"))]
fn main() {}
