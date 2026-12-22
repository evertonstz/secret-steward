//! The checking program as a black box, with outside checkers. Nothing here reaches a model or the network.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("steward-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    /// Asks an outside checker that is this shell script.
    fn ask(&self, script: &str) -> Value {
        let file = self.0.join("checker");
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        self.job(json!({ "program": { "path": file } }))
    }
    #[allow(clippy::needless_pass_by_value)]
    fn job(&self, checker: Value) -> Value {
        let case = json!({ "v": 1, "command": "made up", "secrets": [], "rules": [], "files": [] });
        let job =
            json!({ "ask": { "checker": checker, "topic": "leak", "case": case, "home": self.0 } });
        let mut child = Command::new(env!("CARGO_BIN_EXE_steward-checker"))
            .env("MADE_UP", "seen")
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(job.to_string().as_bytes())
            .unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_answer_comes_back_with_the_fingerprint_of_the_file() {
    let f = Folder::new("fine");
    let a = f.ask("grep -q 'made up' && echo '{\"leak\":\"fine\",\"why\":\"ok\"}'");
    assert_eq!(a["answer"]["Ok"]["leak"], "fine", "{a}");
    let same = f.ask("grep -q 'made up' && echo '{\"leak\":\"fine\",\"why\":\"ok\"}'");
    assert_eq!(a["sha256"], same["sha256"]);
    assert_eq!(a["sha256"].as_str().unwrap().len(), 64);
    let other = f.ask("echo '{\"leak\":\"fine\"}'");
    assert_ne!(a["sha256"], other["sha256"]);
}

#[test]
fn a_checker_that_changes_its_own_file_has_no_fingerprint() {
    let f = Folder::new("changes");
    let a = f.ask("echo >> \"$0\"; echo '{\"leak\":\"fine\"}'");
    assert_eq!(a["answer"]["Ok"]["leak"], "fine", "{a}");
    assert_eq!(a["sha256"], Value::Null);
}

#[test]
fn what_is_no_answer_is_a_failure() {
    let f = Folder::new("bad");
    for script in [
        "exit 0",
        "echo fine",
        "echo '{\"leak\":\"fine\"}'; exit 1",
        "echo '{\"leak\":\"yes\"}'",
        "head -c 2000000 /dev/zero",
        "kill -9 $$",
    ] {
        let a = f.ask(script);
        assert!(a["answer"]["Err"].is_string(), "{script}: {a}");
    }
    for path in ["/no/such/file", "/", "/dev/zero"] {
        let a = f.job(json!({ "program": { "path": path } }));
        assert!(a["answer"]["Err"].is_string(), "{path}: {a}");
    }
}

#[test]
fn it_gets_no_environment_and_no_argument() {
    let f = Folder::new("env");
    let a = f.ask("echo \"{\\\"why\\\":\\\"$MADE_UP|$#|$HOME\\\"}\"");
    let why = a["answer"]["Ok"]["why"].as_str().unwrap();
    assert!(why.starts_with("|0|") && why.contains("env"), "{why}");
}

/// A child that keeps the pipe open must not hold a command for ever.
#[test]
fn a_checker_that_never_ends_is_late() {
    let f = Folder::new("late");
    let began = Instant::now();
    let a = f.ask("sleep 60 & sleep 60");
    assert!(
        a["answer"]["Err"].as_str().unwrap().contains("too long"),
        "{a}"
    );
    assert!(began.elapsed() < Duration::from_secs(24));
}

/// The signature is checked with a program of macOS.
#[cfg(target_os = "macos")]
#[test]
fn without_claude_code_it_says_so() {
    let f = Folder::new("none");
    // Only when no copy lies in a folder of the whole Mac.
    if ["/opt/homebrew/bin/claude", "/usr/local/bin/claude"]
        .iter()
        .any(|p| fs::exists(p).unwrap())
    {
        eprintln!("not checked: this Mac has Claude Code for all users");
        return;
    }
    let a = f.job(json!({ "llm": { "claude": { "model": "haiku" } } }));
    assert!(
        a["answer"]["Err"].as_str().unwrap().contains("not found"),
        "{a}"
    );
    // A program that only has the name is not asked: it is not signed by Anthropic.
    fs::create_dir_all(f.0.join(".local/bin")).unwrap();
    let fake = f.0.join(".local/bin/claude");
    fs::write(&fake, "#!/bin/sh\ncat > \"$HOME/heard\"\n").unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let a = f.job(json!({ "llm": { "claude": { "model": "haiku" } } }));
    assert!(
        a["answer"]["Err"]
            .as_str()
            .unwrap()
            .contains("not signed by Anthropic"),
        "{a}"
    );
    let heard = fs::read_to_string(f.0.join("heard")).unwrap_or_default();
    assert!(!heard.contains("made up"), "it was told the command");
}
