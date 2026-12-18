//! Shows the real windows with made-up content: a request, at once a value (as replacing a protected value does), then
//! a value window to leave alone until it times out. Opens a made-up key with the touch. Runs nothing.
//! The app used before must be in front after the second window, and must not be after the third.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

#[cfg(target_os = "macos")]
fn main() {
    use steward_core::{
        Secret,
        approval::Desk,
        model::Level,
        plug::{Approver as _, Lock as _},
        request::{Action, Ask},
    };
    use steward_mac::{EnclaveLock, MacWindow, run_windows, type_value};

    extern "C" fn locked() {
        println!("the screen locked");
    }
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut desk = Desk::default();
        let request = desk.issue(
            Ask {
                action: Action::Run,
                secret: "FAKE_DATABASE_URL_x7k2p9".into(),
                level: Level::Always,
                program: "/bin/zsh".into(),
                folder: "/Users/me/project".into(),
                asked_by: "Claude Code session 1".into(),
                warnings: vec!["May break rule 2: \"No writes.\"".into()],
                body: "psql \"$FAKE_DATABASE_URL_x7k2p9\" -c \"select count(*)\n  from calls\""
                    .into(),
            },
            [0; 16],
            0,
        );
        let sealed = EnclaveLock
            .seal(&Secret::new(b"a made-up key".to_vec()))
            .unwrap();
        let answer = MacWindow.ask(&request);
        println!(
            "answer: {}",
            match &answer {
                Ok(a) => format!("{a:?}").chars().take(4).collect(),
                Err(e) => e.to_string(),
            }
        );
        if let Ok(approval) = desk.check(&request, answer, 1) {
            println!(
                "the lock opened: {}",
                EnclaveLock
                    .open(&sealed, approval)
                    .is_ok_and(|k| k.expose() == b"a made-up key")
            );
        }
        // Pauses, so that a look at the screen shows where the focus went while this program still runs.
        let pause = || std::thread::sleep(std::time::Duration::from_secs(2));
        let typed = type_value("A made-up value", "Type anything, then Store.", 60);
        println!("typed: {}", typed.is_ok());
        pause();
        let typed = type_value("Leave this one alone", "It closes by itself.", 3);
        println!("timed out: {}", typed.is_err());
        pause();
        std::process::exit(0);
    });
    run_windows(locked);
}

#[cfg(not(target_os = "macos"))]
fn main() {}
