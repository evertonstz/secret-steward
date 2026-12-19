//! The program as a black box, with a fake person and a fake lock (seam 1 of the spec).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

const VALUE: &str = "fake-secret-value-123456";
const DB: &str = "DB_URL_a1b2c3";
const OTHER: &str = "TOKEN_z9y8x7";

/// Examples are built with the tests, beside them.
fn program() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    target.join("debug/examples/fake-steward")
}

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        // A short path: a socket's name holds about 100 characters.
        let w = Self {
            dir: tempfile::Builder::new()
                .prefix("ss")
                .tempdir_in("/tmp")
                .unwrap(),
        };
        w.put("session", "77");
        fs::create_dir(w.root()).unwrap();
        w
    }
    /// The workspace of every command. It is reached through `/tmp`, a link, as a plugin may spell it.
    fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }
    fn with(level: &str) -> Self {
        let w = Self::new();
        w.add(DB, level, &json!({}));
        w
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn put(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }
    fn answers(&self, lines: &[&str]) {
        self.put(
            "answers",
            &lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        );
    }
    fn asked(&self) -> usize {
        self.read("asked").matches("\n---\n").count()
    }
    fn cmd(&self) -> Command {
        let mut c = Command::new(program());
        c.env("FAKE_STEWARD_DIR", self.dir.path())
            .env_remove("REX_BLOCK")
            .env("SHELL", "/bin/bash");
        c
    }
    fn call(&self, request: &Value) -> Value {
        let mut child = self
            .cmd()
            .arg("call")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains(VALUE),
            "an answer holds the value"
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn add(&self, name: &str, level: &str, more: &Value) {
        self.put("values", &format!("{VALUE}\n"));
        let mut r = json!({ "op": "add", "name": name, "base": &name[..name.len() - 7], "description": "a fake one", "home": self.root(), "by": "person", "level": level });
        r.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let a = self.call(&r);
        assert_eq!(a["ok"], true, "{a}");
        assert_eq!(a["secret"]["level"], level);
    }
    fn run_as(&self, ticket: &str, names: &str, command: &str) -> Output {
        self.run_in(&self.root(), &self.root(), None, ticket, names, command)
    }
    /// `root` and `main` are what the caller claims; `folder` is where the command really runs.
    fn run_in(
        &self,
        folder: &Path,
        root: &Path,
        main: Option<&Path>,
        ticket: &str,
        names: &str,
        command: &str,
    ) -> Output {
        let mut c = self.cmd();
        c.args(["run", "--ticket", ticket, "--names", names, "--root"])
            .arg(root);
        if let Some(main) = main {
            c.arg("--main").arg(main);
        }
        c.args(["--", command])
            .current_dir(folder)
            .output()
            .unwrap()
    }
    fn run(&self, command: &str) -> Output {
        self.run_as(&"a".repeat(32), DB, command)
    }
    /// Runs and checks that nothing happened. The answer is the message.
    fn refused(&self, names: &str, command: &str) -> String {
        let mark = self.path("ran");
        let out = self.run_as(
            &"b".repeat(32),
            names,
            &format!("touch {}; {command}", mark.display()),
        );
        assert_eq!(out.status.code(), Some(126), "{}", text(&out.stdout));
        assert!(!mark.exists(), "the command ran");
        assert_eq!(out.stdout, [] as [u8; 0]);
        text(&out.stderr)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // No agent outlives its test: the fake main loop ends when the folder is gone, which the tempdir sees to.
        let _ = fs::remove_file(self.path("answers"));
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn wait_for(what: impl Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(start.elapsed() < Duration::from_secs(15), "waited too long");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_approved_command_runs_once_with_its_output_masked() {
    let w = World::with("always");
    w.answers(&["yes"]);
    let out = w.run("echo \"out $DB_URL_a1b2c3\"; echo \"err $DB_URL_a1b2c3\" >&2; printf %s \"$DB_URL_a1b2c3\" | base64; exit 7");
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(
        text(&out.stdout),
        "out [secret:DB_URL_a1b2c3]\n[secret:DB_URL_a1b2c3]\n"
    );
    assert_eq!(text(&out.stderr), "err [secret:DB_URL_a1b2c3]\n");
    assert_eq!(w.asked(), 1);
    assert!(w.read("asked").contains("The AI checks did not run"));
}

#[test]
fn no_silence_failure_and_a_changed_text_run_nothing() {
    let w = World::with("always");
    for (answer, says) in [
        ("no", "said no"),
        ("silence", "within a minute"),
        ("broken", "broken on purpose"),
        ("yes to another text", "different request"),
        ("yes with passkey", "no passkey lock"),
    ] {
        w.answers(&[answer]);
        let message = w.refused(DB, "true");
        assert!(
            message.starts_with("secret-steward: ") && message.contains(says),
            "{answer}: {message}"
        );
    }
}

#[test]
fn once_per_session_asks_again_only_when_it_locked() {
    let w = World::with("session");
    w.add(OTHER, "session", &json!({}));
    let runs = |names: &str| w.run_as(&"a".repeat(32), names, "true").status.success();
    w.answers(&["yes"]);
    assert!(runs(DB) && runs(DB));
    assert_eq!(w.asked(), 1);
    assert!(!runs(OTHER), "another secret asks");
    w.put("session", "78");
    assert!(!runs(DB), "another session asks");
    w.put("session", "77");
    assert!(runs(DB), "the first session is still open");
    w.put("lock-screen", "");
    wait_for(|| w.path("screen-locked").exists());
    assert!(!runs(DB), "a locked screen locks");
    w.answers(&["yes"]);
    assert!(runs(DB));
    w.put("ahead", "1800");
    assert!(!runs(DB), "30 unused minutes lock");
    w.answers(&["yes"]);
    assert!(runs(DB));
    w.put("dead", "");
    thread::sleep(Duration::from_millis(5500));
    assert!(!runs(DB), "an ended session locks");
}

#[test]
fn always_ask_asks_twice_for_the_same_command() {
    let w = World::with("always");
    w.answers(&["yes", "yes"]);
    assert!(w.run("true").status.success() && w.run("true").status.success());
    assert_eq!(w.asked(), 2);
}

#[test]
fn no_prompt_asks_nobody() {
    let w = World::with("open");
    assert_eq!(
        text(&w.run("echo $DB_URL_a1b2c3").stdout),
        "[secret:DB_URL_a1b2c3]\n"
    );
    assert_eq!(w.asked(), 0);
}

#[test]
fn a_program_list_refuses_all_but_a_plain_call() {
    let w = World::new();
    w.add(DB, "always", &json!({ "programs": ["echo"] }));
    let message = w.refused(DB, "true");
    assert!(message.contains("plain echo command"), "{message}");
    for bad in ["echo x | cat", "cat x", "sh -c echo"] {
        assert_eq!(w.run(bad).status.code(), Some(126), "{bad}");
    }
    assert_eq!(w.asked(), 0);
    w.answers(&["yes"]);
    let out = w.run("echo 'a b' \"$DB_URL_a1b2c3\"");
    assert_eq!(text(&out.stdout), "a b [secret:DB_URL_a1b2c3]\n");
    assert!(w.read("asked").contains("program: /bin/echo") || w.read("asked").contains("/echo\n"));
}

#[test]
fn the_folder_carries_over_once() {
    let w = World::with("open");
    let ticket = "c".repeat(32);
    assert!(w.run_as(&ticket, DB, "cd /usr/bin").status.success());
    let cwd = || text(&w.cmd().args(["cwd", &ticket]).output().unwrap().stdout);
    assert_eq!(cwd(), "/usr/bin");
    assert_eq!(cwd(), "");
    assert_eq!(
        text(
            &w.cmd()
                .args(["cwd", "../../../etc/passwd"])
                .output()
                .unwrap()
                .stdout
        ),
        ""
    );
}

#[test]
fn claude_makes_it_stricter_and_the_person_looser() {
    let w = World::with("session");
    let edit = |by: &str, level: &str| {
        w.call(&json!({ "op": "edit", "name": DB, "by": by, "level": level }))
    };
    assert_eq!(edit("agent", "open")["error"], "not_allowed");
    assert_eq!(edit("agent", "always")["secret"]["level"], "always");
    assert_eq!(edit("person", "session")["error"], "declined");
    w.answers(&["yes"]);
    assert_eq!(edit("person", "session")["secret"]["level"], "session");
    assert!(w.read("asked").contains("action: change"));
}

#[test]
fn a_second_lock_opens_one_secret_until_it_is_removed() {
    let w = World::with("always");
    w.add(OTHER, "always", &json!({}));
    let with_passkey = |name: &str| {
        w.answers(&["yes with passkey"]);
        w.run_as(&"a".repeat(32), name, "true").status.success()
    };
    assert!(!with_passkey(DB));
    w.answers(&["yes"]);
    assert_eq!(
        w.call(&json!({ "op": "lock_add", "name": DB, "lock": "passkey" }))["secret"]["locks"],
        json!(["mac", "passkey"])
    );
    assert!(with_passkey(DB));
    assert!(!with_passkey(OTHER), "each secret has its own locks");
    w.answers(&["yes", "yes"]);
    assert!(
        w.run("true").status.success(),
        "the first lock still opens it"
    );
    assert_eq!(
        w.call(&json!({ "op": "lock_remove", "name": DB, "lock": "passkey" }))["secret"]["locks"],
        json!(["mac"])
    );
    assert!(!with_passkey(DB));
    assert_eq!(
        w.call(&json!({ "op": "lock_add", "name": DB, "lock": "nosuch" }))["error"],
        "invalid"
    );
}

#[test]
fn a_command_cannot_borrow_the_scope_of_a_workspace_it_is_not_in() {
    let w = World::with("open");
    let ticket = "e".repeat(32);
    let other = w.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    let say = |o: &Output| text(&o.stderr);
    // The secret belongs to `repo`; the command runs in `other` and only says it is in `repo`.
    let out = w.run_in(&other, &w.root(), None, &ticket, DB, "echo $DB_URL_a1b2c3");
    assert_eq!(out.status.code(), Some(126), "{}", say(&out));
    assert!(
        say(&out).contains("not inside the workspace"),
        "{}",
        say(&out)
    );
    assert_eq!(out.stdout, [] as [u8; 0]);
    // A repository it is not in.
    let out = w.run_in(&w.root(), &w.root(), Some(&other), &ticket, DB, "true");
    assert_eq!(out.status.code(), Some(126));
    assert!(
        say(&out).contains("not the one it runs in"),
        "{}",
        say(&out)
    );
    // A folder inside the workspace, reached through the link, is fine.
    let sub = w.root().join("sub");
    fs::create_dir(&sub).unwrap();
    assert!(
        w.run_in(&sub, &w.root(), None, &ticket, DB, "true")
            .status
            .success()
    );
}

#[test]
fn a_linked_worktree_runs_with_the_main_repository_the_helper_found() {
    let w = World::with("open");
    let (main, work) = (w.dir.path().join("main"), w.dir.path().join("work"));
    let admin = main.join(".git/worktrees/work");
    fs::create_dir_all(&admin).unwrap();
    fs::create_dir(&work).unwrap();
    let (cmain, cwork) = (main.canonicalize().unwrap(), work.canonicalize().unwrap());
    fs::write(
        work.join(".git"),
        format!("gitdir: {}\n", cmain.join(".git/worktrees/work").display()),
    )
    .unwrap();
    fs::write(cmain.join(".git/worktrees/work/commondir"), "../..\n").unwrap();
    fs::write(
        cmain.join(".git/worktrees/work/gitdir"),
        format!("{}\n", cwork.join(".git").display()),
    )
    .unwrap();
    // A secret that only the repository `main` is granted.
    w.answers(&["yes"]);
    let g =
        w.call(&json!({ "op": "grant", "name": DB, "by": "person", "key": cmain, "kind": "repo" }));
    assert_eq!(g["ok"], true, "{g}");
    let ticket = "f".repeat(32);
    // Not in `main` itself, so the home does not cover it; the grant does, once the helper knows the repository.
    let ok = |claimed: Option<&Path>| {
        w.run_in(&work, &work, claimed, &ticket, DB, "true")
            .status
            .success()
    };
    assert!(ok(None), "the helper finds the repository itself");
    assert!(ok(Some(&cmain)));
    assert!(
        !ok(Some(&w.root())),
        "a repository that is not the one it runs in"
    );
}

#[test]
fn changes_that_loosen_or_destroy_need_the_person_at_every_level() {
    for level in ["open", "session", "always"] {
        let w = World::with(level);
        let call = |r: Value| w.call(&r)["error"].as_str().unwrap_or("ok").to_owned();
        assert_eq!(
            call(json!({ "op": "remove", "name": DB })),
            "declined",
            "{level}"
        );
        assert_eq!(
            call(
                json!({ "op": "grant", "name": DB, "by": "agent", "key": "/usr", "kind": "path" })
            ),
            "not_allowed"
        );
        assert_eq!(
            call(
                json!({ "op": "grant", "name": DB, "by": "person", "key": "/usr", "kind": "path" })
            ),
            "declined"
        );
        assert_eq!(
            call(json!({ "op": "lock_add", "name": DB, "lock": "passkey" })),
            "declined"
        );
        assert_eq!(w.asked(), 3, "{level}: the window opened for each");
        w.answers(&["yes"]);
        assert_eq!(call(json!({ "op": "remove", "name": DB })), "ok");
        assert_eq!(w.call(&json!({ "op": "list" }))["secrets"], json!([]));
    }
}

#[test]
fn a_new_value_for_a_protected_secret_is_typed_only_after_a_touch() {
    for level in ["session", "always"] {
        let w = World::with(level);
        w.put("values", "a-new-fake-value-654321\n");
        let set = || w.call(&json!({ "op": "set_value", "name": DB, "by": "agent" }));
        assert_eq!(set()["error"], "declined", "{level}");
        assert_eq!(
            w.read("values"),
            "a-new-fake-value-654321\n",
            "{level}: a value was asked for after a refusal"
        );
        w.answers(&["yes"]);
        assert_eq!(set()["ok"], true, "{level}");
        assert_eq!(w.read("values"), "");
    }
    let w = World::with("open");
    w.put("values", "a-new-fake-value-654321\n");
    assert_eq!(
        w.call(&json!({ "op": "set_value", "name": DB, "by": "person" }))["ok"],
        true
    );
    assert_eq!(w.asked(), 0, "no prompt, no touch");
}

#[test]
fn a_plain_call_cannot_set_a_variable_that_loads_code() {
    let w = World::new();
    w.add(DB, "open", &json!({ "programs": ["echo"] }));
    let out = w.run("PAGER=/tmp/x echo \"$DB_URL_a1b2c3\"");
    assert_eq!(out.status.code(), Some(126), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("PAGER cannot be set"),
        "{}",
        text(&out.stderr)
    );
    assert_eq!(out.stdout, [] as [u8; 0]);
}

#[test]
fn warnings_reach_the_window() {
    let w = World::with("always");
    let ticket = "d".repeat(32);
    assert_eq!(w.call(&json!({ "op": "warn", "ticket": ticket, "warnings": ["May break rule 1\nfolder: /evil"] }))["ok"], true);
    w.answers(&["yes"]);
    assert!(w.run_as(&ticket, DB, "true").status.success());
    assert!(w.read("asked").contains(
        "warning: From the plugin, not checked by the helper: May break rule 1\\u{a}folder: /evil\n"
    ));
    assert!(!w.read("asked").contains("did not run"));
}

#[test]
fn an_unsigned_program_refuses_and_says_what_to_run() {
    let w = World::with("open");
    w.put("unsigned", "");
    assert!(w.refused(DB, "true").contains("Run: secret-steward setup"));
    assert_eq!(w.call(&json!({ "op": "list" }))["error"], "unsigned");
    assert_eq!(w.call(&json!({ "op": "status" }))["signed"], false);
}

#[test]
fn another_program_on_the_socket_gets_nothing() {
    let w = World::with("open");
    w.put("stranger", "");
    assert!(w.refused(DB, "true").contains("another program"));
}

#[test]
fn the_list_shows_everything_but_values() {
    let w = World::with("open");
    let added = w.call(&json!({ "op": "rule_add", "name": DB, "by": "agent", "kind": "block", "text": "no writes" }));
    assert_eq!(
        (added["ok"].as_bool(), added["id"].as_u64()),
        (Some(true), Some(1))
    );
    w.answers(&["yes", "yes"]);
    let a = w
        .call(&json!({ "op": "grant", "name": DB, "by": "person", "key": "/usr", "kind": "path" }));
    assert_eq!(a["ok"], true, "{a}");
    w.call(&json!({ "op": "grant", "name": DB, "by": "person", "key": "/no/such/folder", "kind": "path" }));
    let list = w.call(&json!({ "op": "list" }));
    let s = &list["secrets"][0];
    assert_eq!(
        (
            s["name"].as_str(),
            s["describedBy"].as_str(),
            s["locks"][0].as_str()
        ),
        (Some(DB), Some("person"), Some("mac"))
    );
    assert_eq!(s["rules"][0]["text"], "no writes");
    assert_eq!(list["grants"].as_array().unwrap().len(), 1, "{list}");
    assert!(s.get("sealed").is_none());
    assert_eq!(
        w.call(&json!({ "op": "mask", "names": [DB], "text": format!("x {VALUE}") }))["text"],
        "x [secret:DB_URL_a1b2c3]"
    );
}

#[test]
fn a_cancelled_or_empty_value_stores_nothing() {
    let w = World::new();
    let r = json!({ "op": "add", "name": DB, "base": "DB_URL", "description": "d", "home": w.root(), "by": "agent", "level": "session" });
    assert_eq!(w.call(&r)["error"], "declined");
    assert_eq!(w.call(&json!({ "op": "list" }))["secrets"], json!([]));
    assert_eq!(w.call(&json!({ "op": "nonsense" }))["error"], "invalid");
    assert_eq!(w.call(&json!({ "op": "add", "name": "bad", "base": "bad", "description": "d", "home": w.root(), "by": "agent", "level": "open" }))["error"], "invalid");
}

#[test]
fn the_value_is_in_no_file_of_a_protected_secret() {
    let w = World::with("always");
    w.answers(&["yes"]);
    w.run("echo $DB_URL_a1b2c3");
    let mut folders = vec![w.dir.path().to_owned()];
    while let Some(d) = folders.pop() {
        for f in fs::read_dir(d).unwrap().flatten() {
            if f.file_type().unwrap().is_dir() {
                folders.push(f.path());
            } else if let Ok(b) = fs::read(f.path()) {
                assert!(!text(&b).contains(VALUE), "{}", f.path().display());
            }
        }
    }
}

/// `setup` runs as the unsigned copy, which the agent does not answer, and an update replaces the agent's file.
#[cfg(target_os = "macos")]
#[test]
fn setup_ends_an_agent_that_would_not_listen_to_it() {
    let w = World::with("open");
    let is_running = || {
        fs::File::open(w.path("data/agent.lock"))
            .unwrap()
            .try_lock()
            .is_err()
    };
    assert!(is_running());
    assert!(secret_steward::agent::end(&w.path("data")));
    assert!(!is_running());
    // Nothing to end is fine, and the next use starts a new one.
    assert!(secret_steward::agent::end(&w.path("data")));
    assert_eq!(w.call(&json!({ "op": "list" }))["ok"], true);
    assert!(is_running());
    // Without its lock file it cannot be found, and that is not taken for gone.
    fs::remove_file(w.path("data/agent.lock")).unwrap();
    assert!(!secret_steward::agent::end(&w.path("data")));
}

fn homebrew_has(w: &World, version: &str) {
    w.put("homebrew.json", &json!({ "version": version }).to_string());
}

fn status(w: &World) -> String {
    let out = w.cmd().arg("status").output().unwrap();
    assert!(out.status.success());
    text(&out.stdout)
}

/// Whichever copy is asked, the answer is about the installed one.
#[test]
fn status_tells_the_person_about_the_installed_program() {
    let w = World::new();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(status(&w), format!("Installed: {version}, signed\n"));
    homebrew_has(&w, "999.0.0");
    assert_eq!(
        status(&w),
        format!("Installed: {version}, signed\nUpdate ready: 999.0.0. Run: secret-steward setup\n")
    );
    w.put("unsigned", "");
    assert!(status(&w).starts_with(&format!("Installed: {version}, not signed\n")));
    w.put("not-installed", "");
    assert_eq!(status(&w), "Not installed yet. Run: secret-steward setup\n");
}

#[test]
fn a_downloaded_update_is_in_the_answers_until_it_is_installed() {
    let w = World::with("open");
    let updates = || ["status", "list"].map(|op| w.call(&json!({ "op": op }))["update"].clone());
    assert_eq!(updates(), [Value::Null, Value::Null]);
    homebrew_has(&w, "999.0.0");
    assert_eq!(updates(), [json!("999.0.0"), json!("999.0.0")]);
    // The folder is the user's, so any program can write there: only a newer version number gets through.
    for other in [
        env!("CARGO_PKG_VERSION"),
        "0.0.1",
        "999.0.0; rm x",
        "999.0",
        "",
    ] {
        homebrew_has(&w, other);
        assert_eq!(updates(), [Value::Null, Value::Null], "{other}");
    }
    w.put("homebrew.json", "not json");
    assert_eq!(updates(), [Value::Null, Value::Null]);
    // Opening a pipe waits for a writer: one put there must not hold up every secret.
    fs::remove_file(w.path("homebrew.json")).unwrap();
    let made = Command::new("mkfifo")
        .arg(w.path("homebrew.json"))
        .status()
        .unwrap();
    assert!(made.success());
    for op in ["status", "list"] {
        let mut child = w
            .cmd()
            .arg("call")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(json!({ "op": op }).to_string().as_bytes())
            .unwrap();
        let began = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if began.elapsed() > Duration::from_secs(5) {
                child.kill().unwrap();
                panic!("{op} waits for the pipe");
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    assert_eq!(updates(), [Value::Null, Value::Null]);
}

/// Setup reads the store once with the new program, so that macOS asks for its permission then and not later.
#[test]
fn setup_can_tell_whether_the_new_program_reads_the_store() {
    assert!(secret_steward::setup::reads_store(
        World::with("open").cmd()
    ));
    let w = World::new();
    w.put("store.json", "damaged");
    assert!(!secret_steward::setup::reads_store(w.cmd()));
}

/// The agent's window asks, also when the command runs in Rex: there the caller would offer a terminal.
#[test]
fn a_value_is_typed_in_the_window_also_inside_rex() {
    let w = World::new();
    w.put("values", &format!("{VALUE}\n"));
    let mut child = w
        .cmd()
        .arg("call")
        .env("REX_BLOCK", "block:made-up")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let add = json!({ "op": "add", "name": DB, "base": "DB_URL", "description": "a fake one", "home": w.root(), "by": "person", "level": "open" });
    child
        .stdin
        .take()
        .unwrap()
        .write_all(add.to_string().as_bytes())
        .unwrap();
    let answer: Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(w.read("values"), "", "the window was not asked");
}
