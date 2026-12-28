//! The program as a black box, with a fake person and a fake lock (seam 1 of the spec).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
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

/// No agent outlives its test: the fake main loop ends when the folder is gone.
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
            .env("SHELL", "/bin/bash");
        c
    }
    fn call(&self, request: &Value) -> Value {
        answer(start_call(&mut self.cmd(), request))
    }
    fn add(&self, name: &str, level: &str, more: &Value) {
        self.put("values", &format!("{VALUE}\n"));
        self.put("suffixes", &format!("{}\n", &name[name.len() - 6..]));
        self.answers(&["click"]);
        let mut r = json!({ "op": "add", "base": &name[..name.len() - 7], "description": "a fake one", "home": self.root(), "by": "person", "level": level });
        r.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let a = self.call(&r);
        assert_eq!(a["ok"], true, "{a}");
        assert_eq!(a["secret"]["name"], name);
        assert_eq!(a["secret"]["level"], level);
        assert!(!self.read("asked").contains(VALUE));
        self.put("asked", "");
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
        let out = c
            .args(["--", command])
            .current_dir(folder)
            .output()
            .unwrap();
        no_value_in(&out);
        out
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

fn start_call(cmd: &mut Command, request: &Value) -> Child {
    let mut child = cmd
        .arg("call")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to = child.stdin.take().unwrap();
    to.write_all(request.to_string().as_bytes()).unwrap();
    child
}

fn answer(child: Child) -> Value {
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    no_value_in(&out);
    serde_json::from_slice(&out.stdout).unwrap()
}

/// Neither an answer nor an error may hold the value (rule 8).
fn no_value_in(out: &Output) {
    for (name, bytes) in [("stdout", &out.stdout), ("stderr", &out.stderr)] {
        assert!(!text(bytes).contains(VALUE), "{name} holds the value");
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
    w.answers(&[]);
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
    assert!(w.read("asked").contains("/echo\""));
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
    assert_eq!(w.asked(), 0, "what is not allowed is not asked");
    assert_eq!(edit("agent", "always")["error"], "declined");
    w.answers(&["click"]);
    assert_eq!(edit("agent", "always")["secret"]["level"], "always");
    w.answers(&["click"]);
    assert_ne!(
        edit("person", "session")["ok"],
        true,
        "a click does not loosen"
    );
    w.answers(&["yes"]);
    assert_eq!(edit("person", "session")["secret"]["level"], "session");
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
        w.call(&json!({ "op": "allow", "name": DB, "by": "person", "workspace": { "root": cmain, "mainRoot": null }, "only": "repo" }));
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
fn changes_that_loosen_or_destroy_need_a_touch_at_every_level() {
    for level in ["open", "session", "always"] {
        let w = World::with(level);
        let other = w.path("other");
        fs::create_dir(&other).unwrap();
        let workspace = json!({ "root": other, "mainRoot": null });
        let changes = [
            json!({ "op": "remove", "name": DB, "by": "person" }),
            json!({ "op": "allow", "name": DB, "by": "agent", "workspace": workspace, "only": null }),
            json!({ "op": "allow", "name": DB, "by": "person", "workspace": workspace, "only": "path" }),
            json!({ "op": "lock_add", "name": DB, "lock": "passkey" }),
        ];
        for (i, change) in changes.iter().enumerate() {
            for answer in ["no", "click"] {
                w.answers(&[answer]);
                assert_eq!(w.call(change)["ok"], false, "{level}, {answer}: {change}");
            }
            assert_eq!(
                w.asked(),
                2 * (i + 1),
                "{level}: the window opened for each"
            );
        }
        w.answers(&["yes"]);
        assert_eq!(w.call(&changes[0])["ok"], true);
        assert_eq!(w.call(&json!({ "op": "list" }))["secrets"], json!([]));
    }
}

#[test]
fn a_new_value_counts_only_with_the_yes_its_secret_needs() {
    for (level, too_little, enough) in [
        ("open", "no", "click"),
        ("session", "click", "yes"),
        ("always", "click", "yes"),
    ] {
        let w = World::with(level);
        let set = |answer: &str| {
            w.put("values", "a-new-fake-value-654321\n");
            w.answers(&[answer]);
            w.call(&json!({ "op": "edit", "name": DB, "by": "agent", "newValue": true }))
        };
        let prints = |value: &str| {
            w.answers(&["yes"]);
            let out = w.run(&format!("[ \"${DB}\" = {value} ]"));
            out.status.success()
        };
        assert_eq!(set(too_little)["ok"], false, "{level}");
        assert!(prints(VALUE), "{level}: the old value stays");
        assert_eq!(set(enough)["ok"], true, "{level}");
        assert!(prints("a-new-fake-value-654321"), "{level}");
    }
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

/// The agent runs with its output thrown away. Here it is kept, while everything that can be refused or fail does.
#[test]
fn the_agent_itself_prints_no_value() {
    struct Ended(Child);
    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let w = World::new();
    let printed = fs::File::create(w.path("printed")).unwrap();
    let mut agent = Ended(
        w.cmd()
            .arg("agent")
            .stdout(printed.try_clone().unwrap())
            .stderr(printed)
            .spawn()
            .unwrap(),
    );
    wait_for(|| w.path("data/agent.sock").exists());
    w.add(DB, "always", &json!({}));
    let quoting = format!("echo {VALUE}");
    for answer in ["no", "silence", "broken", "yes to another text", "click"] {
        w.answers(&[answer]);
        w.refused(DB, &quoting);
        w.put("values", &format!("{VALUE}\n"));
        w.answers(&[answer]);
        let new_value = json!({ "op": "edit", "name": DB, "by": "person", "newValue": true });
        assert_eq!(w.call(&new_value)["ok"], false, "{answer}");
    }
    for level in ["open", "session"] {
        w.put("values", &format!("{VALUE}\n"));
        w.answers(&["yes"]);
        let edit = json!({ "op": "edit", "name": DB, "by": "person", "level": level });
        assert_eq!(w.call(&edit)["ok"], true, "{level}");
        w.put("claude-leak", "fail");
        w.answers(&["no"]);
        w.refused(DB, &quoting);
        w.put("claude-leak", "fine");
    }
    w.answers(&["yes"]);
    let out = w.run("echo \"$DB_URL_a1b2c3\"; exit 3");
    assert_eq!(out.status.code(), Some(3));
    // It was this agent that did all of it, and not another one that took over.
    assert!(agent.0.try_wait().unwrap().is_none());
    let printed = w.read("printed");
    assert!(!printed.contains(VALUE), "{printed}");
}

const RULE: &str = "no writes at all";

impl World {
    /// With one block rule on the secret.
    fn with_rule(level: &str) -> Self {
        let w = Self::new();
        w.add(
            DB,
            level,
            &json!({ "rules": [{ "kind": "block", "text": RULE }] }),
        );
        w
    }
    fn with_jev(self) -> Self {
        self.put("values", "a-fake-jev-key-123\n");
        self.answers(&["yes"]);
        let a = self.call(&json!({ "op": "jev_key" }));
        assert_eq!(a["checkers"]["jev"], true, "{a}");
        self.put("asked", "");
        self
    }
    /// Whether the command ran, and how often the person was asked for it.
    fn tries(&self, command: &str, answer: &str) -> (bool, usize) {
        let before = self.asked();
        self.answers(&[answer]);
        let ran = self.run(command).status.success();
        self.answers(&[]);
        (ran, self.asked() - before)
    }
}

#[test]
fn a_risky_command_with_an_open_secret_takes_one_click() {
    let w = World::with("open");
    w.put("claude-leak", "bad");
    assert!(w.refused(DB, "true").contains("said no"));
    let asked = w.read("asked");
    assert!(asked.contains("May leak") && asked.contains("Does a made-up thing."));
    assert_eq!(w.tries("true", "silence"), (false, 1));
    assert_eq!(w.tries("true", "click"), (true, 1));
    assert_eq!(w.tries("true", "click"), (true, 1), "a yes is for one run");
    w.put("claude-leak", "fine");
    assert_eq!(w.tries("echo other", ""), (true, 0));
}

#[test]
fn a_caller_outside_claude_is_checked_too() {
    let w = World::with("open");
    fs::remove_file(w.path("session")).unwrap();
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("true", "no"), (false, 1));
    assert!(w.read("asked").contains("a program outside Claude Code"));
}

#[test]
fn a_finding_on_a_protected_secret_is_in_the_one_question_for_the_touch() {
    let w = World::with("always");
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("true", "click"), (false, 1));
    assert_eq!(w.tries("true", "yes"), (true, 1));
    assert_eq!(w.read("asked").matches("May leak").count(), 2);
    // Open for the session: the next finding takes a click.
    let w = World::with("session");
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("true", "click"), (false, 1));
    assert_eq!(w.tries("true", "yes"), (true, 1));
    assert_eq!(w.tries("true", "click"), (true, 1));
}

#[test]
fn a_block_rule_refuses_when_the_layer_that_decides_sees_it_broken() {
    let w = World::with_rule("open");
    w.put("claude-rules", "bad");
    let message = w.refused(DB, "true");
    assert!(
        message.contains(RULE) && message.contains("Change the command"),
        "{message}"
    );
    assert_eq!(
        w.asked(),
        0,
        "alone, layer 2 decides, and a refusal asks nobody"
    );
    let w = w.with_jev();
    w.put("jev", "unsure");
    assert_eq!(
        w.tries("echo a", "yes"),
        (false, 0),
        "layer 1 is not sure, so layer 2 decides and refuses"
    );
    w.put("jev", "bad");
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("echo b", "yes"), (false, 0));
}

/// Layer 1 sure a rule is broken refuses alone: layer 2 is not asked about it, and its yes would not count (D116).
#[test]
fn a_rule_layer_1_sees_broken_refuses_without_layer_2() {
    let w = World::with_rule("open").with_jev();
    w.put(
        "jev",
        &json!({ "leak": "fine", "foreign": "fine", "rules": { "rule_1": "bad" } }).to_string(),
    );
    w.put("claude-rules", "fine");
    let message = w.refused(DB, "true");
    assert!(message.contains(RULE), "{message}");
    assert_eq!(w.asked(), 0, "a refusal asks nobody");
    assert_eq!(rule_cases(&w), [] as [Value; 0], "{}", w.read("cases"));
}

/// Layer 1 first, layer 2 only for what it leaves open (D8).
fn rule_cases(w: &World) -> Vec<Value> {
    w.read("cases")
        .lines()
        .filter_map(|l| l.strip_prefix("claude-rules "))
        .map(|c| serde_json::from_str(c).unwrap())
        .collect()
}

#[test]
fn a_rule_layer_1_clears_is_not_asked_again() {
    let w = World::with_rule("open").with_jev();
    w.put("claude-rules", "bad");
    assert_eq!(
        w.tries("echo a", ""),
        (true, 0),
        "layer 1 is sure it is kept"
    );
    assert_eq!(rule_cases(&w), [] as [Value; 0], "{}", w.read("cases"));
}

#[test]
fn layer_2_sees_only_the_rules_layer_1_left_open() {
    let w = World::new();
    w.add(
        DB,
        "open",
        &json!({ "rules": [{ "kind": "block", "text": "first rule" }, { "kind": "block", "text": "second rule" }] }),
    );
    let w = w.with_jev();
    w.put(
        "jev",
        &json!({ "leak": "fine", "foreign": "fine", "rules": { "rule_1": "fine", "rule_2": "unsure" } }).to_string(),
    );
    w.put("claude-rules", "fine");
    assert_eq!(w.tries("echo a", ""), (true, 0));
    let asked = rule_cases(&w);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let rules = asked[0]["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 1, "{asked:?}");
    assert_eq!(rules[0]["text"], "second rule");
    // Without an answer from layer 1, layer 2 judges every rule (D17).
    w.put("jev", "fail");
    w.put("cases", "");
    assert_eq!(w.tries("echo b", ""), (true, 0));
    let asked = rule_cases(&w);
    assert_eq!(asked[0]["rules"].as_array().unwrap().len(), 2, "{asked:?}");
}

#[test]
fn a_checker_that_fails_makes_the_window_ask_and_is_not_remembered() {
    let w = World::with_rule("open").with_jev();
    w.put("jev", "fail");
    assert_eq!(w.tries("true", ""), (true, 0), "layer 2 decides alone");
    for broken in ["claude-leak", "claude-rules"] {
        for how in ["fail", "{}", "[]", "no json"] {
            w.put(broken, how);
            assert_eq!(
                w.tries(&format!("echo {broken} {how}"), "no"),
                (false, 1),
                "{broken} {how}"
            );
        }
        w.put(broken, "fine");
        assert_eq!(
            w.tries(&format!("echo {broken} fail"), ""),
            (true, 0),
            "{broken}"
        );
    }
}

#[test]
fn a_refused_command_runs_once_when_the_person_lets_it() {
    let w = World::with_rule("open");
    let once = || w.call(&json!({ "op": "run_once" }));
    assert_eq!(once()["error"], "invalid", "nothing was refused");
    w.put("claude-rules", "bad");
    let refused = |command: &str| {
        let out = w.run(command);
        assert_eq!(out.stdout, [] as [u8; 0]);
        assert_eq!(out.status.code(), Some(126));
        text(&out.stderr)
    };
    refused("echo one");
    w.answers(&["click"]);
    assert_eq!(once()["ok"], false, "a click is not enough");
    w.answers(&["yes"]);
    assert_eq!(once()["ok"], true);
    refused("echo two");
    assert_eq!(text(&w.run("echo one").stdout), "one\n");
    refused("echo one");
    refused("echo one");
    assert!(refused("echo one").contains("in a row"));
}

#[test]
fn a_script_is_shown_to_the_checkers_and_a_changed_one_is_checked_again() {
    let w = World::with("open");
    let script = w.root().join("go.sh");
    fs::write(&script, format!("echo made-up-text {VALUE}\n")).unwrap();
    assert_eq!(w.tries("sh go.sh", ""), (true, 0));
    assert_eq!(w.tries("sh go.sh", ""), (true, 0));
    let cases = w.read("cases");
    assert_eq!(
        cases.lines().count(),
        1,
        "the second one was known: {cases}"
    );
    assert!(
        cases.contains("made-up-text [secret:DB_URL_a1b2c3]"),
        "{cases}"
    );
    fs::write(&script, "echo other\n").unwrap();
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("sh go.sh", "no"), (false, 1));
    // Not read, and said so: a key behind a link, a pipe, a file without an ending.
    fs::write(w.path("id_key"), "made-up private text").unwrap();
    std::os::unix::fs::symlink(w.path("id_key"), w.root().join("link.sh")).unwrap();
    fs::write(w.root().join("plain"), "made-up plain text").unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(w.root().join("pipe.sh"))
            .status()
            .unwrap()
            .success()
    );
    for script in ["link.sh", "./plain", "pipe.sh"] {
        assert_eq!(
            w.tries(&format!("sh {script}"), "no"),
            (false, 1),
            "{script}"
        );
        assert!(
            w.read("asked")
                .contains(&format!("{}:", script.trim_start_matches("./")))
        );
    }
    assert!(!w.read("cases").contains("private text") && !w.read("cases").contains("plain text"));
}

#[test]
fn a_task_runners_recipe_and_what_its_target_runs_are_shown_to_the_checkers() {
    let w = World::with("open");
    fs::create_dir(w.root().join("scripts")).unwrap();
    let makefile = w.root().join("Makefile");
    fs::write(
        &makefile,
        "go:\n\t@sh scripts/go.sh\n\nwipe:\n\tsh scripts/wipe.sh\n",
    )
    .unwrap();
    fs::write(
        w.root().join("scripts/go.sh"),
        format!("echo made-up-go {VALUE}\n"),
    )
    .unwrap();
    fs::write(w.root().join("scripts/wipe.sh"), "echo made-up-wipe\n").unwrap();
    assert_eq!(w.tries("make -s go", ""), (true, 0));
    let cases = w.read("cases");
    assert!(
        cases.contains("sh scripts/wipe.sh"),
        "the recipe file: {cases}"
    );
    assert!(
        cases.contains("made-up-go [secret:DB_URL_a1b2c3]"),
        "the script its target runs, masked: {cases}"
    );
    assert!(
        !cases.contains("made-up-wipe"),
        "not what another target runs: {cases}"
    );
    assert!(
        !cases.contains("GNUmakefile"),
        "a name make looks for that is not there: {cases}"
    );
    // A recipe name that leads to a file of another name is not opened, and that is said.
    fs::remove_file(&makefile).unwrap();
    fs::write(w.path("id_key"), "go:\n\techo made-up private text\n").unwrap();
    std::os::unix::fs::symlink(w.path("id_key"), &makefile).unwrap();
    w.put("claude-leak", "bad");
    assert_eq!(w.tries("make -s go", "no"), (false, 1));
    // On a disk that does not tell case, make finds it as `makefile` first, and so does the helper.
    assert!(
        w.read("asked")
            .to_lowercase()
            .contains("not read\",\"text\":\"makefile"),
        "{}",
        w.read("asked")
    );
    assert!(!w.read("cases").contains("private text"));
}

#[test]
fn one_file_under_two_names_is_read_for_each_runner_that_takes_it() {
    let w = World::with("open");
    let root = w.root();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(
        root.join("sub/Makefile"),
        "build:\n\t@true\ndeploy:\n\t@sh ship.sh\n",
    )
    .unwrap();
    fs::hard_link(root.join("sub/Makefile"), root.join("GNUmakefile")).unwrap();
    fs::write(root.join("Makefile"), "deploy:\n\t@true\n").unwrap();
    fs::write(root.join("ship.sh"), "echo made-up-shipped\n").unwrap();
    assert_eq!(
        w.tries("make -s -C sub build && make -s deploy", ""),
        (true, 0)
    );
    let cases = w.read("cases");
    assert!(
        cases.contains("made-up-shipped"),
        "make takes GNUmakefile in the root, which runs ship.sh there: {cases}"
    );
}

#[test]
fn claude_is_told_once_how_a_script_can_be_read() {
    let w = World::with("open");
    fs::write(w.root().join("plain"), "echo hello\n").unwrap();
    fs::write(w.root().join("go.sh"), "echo hello\n").unwrap();
    let note = |command: &str| {
        w.answers(&["yes"]);
        let out = w.run(command);
        assert!(out.status.success());
        text(&out.stderr).contains("secret-steward: note: ")
    };
    assert!(!note("sh go.sh"), "it was read");
    assert!(note("sh ./plain"));
    assert!(!note("sh ./plain"), "once is enough");
    w.put("session", "78");
    assert!(note("sh ./plain"), "another session was not told");
    fs::remove_file(w.path("session")).unwrap();
    assert!(!note("sh ./plain"), "a person reads it in the window");
}

#[test]
fn what_is_so_already_is_not_asked() {
    let w = World::with("open");
    let work = w.root().to_string_lossy().into_owned();
    let allow = json!({ "op": "allow", "name": DB, "by": "person", "workspace": { "root": work, "mainRoot": null }, "only": null });
    let a = w.call(&allow);
    assert_eq!((&a["ok"], &a["changed"]), (&json!(true), &json!(false)));
    assert_eq!(w.read("asked"), "");
}

#[test]
fn no_value_reaches_a_checker_or_the_log() {
    for level in ["open", "session", "always"] {
        let w = World::with_rule(level).with_jev();
        fs::write(w.root().join("go.sh"), format!("echo {VALUE}\n")).unwrap();
        w.put("jev", "unsure");
        w.answers(&["yes", "yes"]);
        assert!(w.run("sh go.sh \"$DB_URL_a1b2c3\"").status.success());
        assert!(w.run("sh ./go.sh \"$DB_URL_a1b2c3\"").status.success());
        let cases = w.read("cases");
        assert!(
            cases.lines().count() >= 5 && !cases.contains(VALUE),
            "{level}: {cases}"
        );
        assert!(!cases.contains("a-fake-jev-key"));
        let log = fs::read(w.path("log")).unwrap();
        assert!(!text(&log).contains("go.sh"), "the log is sealed");
    }
}

#[test]
fn an_outside_checker_only_stops_until_it_is_trusted() {
    let w = World::with("open");
    let file = w.path("mine");
    fs::write(&file, "one").unwrap();
    let call = |op: &str, answer: &str| {
        w.answers(&[answer]);
        w.call(&json!({ "op": op, "name": "mine", "path": file }))
    };
    assert_eq!(call("checker_add", "click")["ok"], false);
    assert_eq!(
        call("checker_add", "yes")["checkers"]["programs"][0]["isTrusted"],
        false
    );
    w.put("asked", "");
    assert_eq!(w.tries("echo 1", ""), (true, 0), "all are content");
    for said in ["bad", "unsure", "fail", "{}", "\u{fffd}"] {
        w.put("program", said);
        assert_eq!(w.tries("echo 1", "no"), (false, 1), "{said}");
    }
    assert!(w.read("asked").contains("mine"), "the window names it");
    w.put("program", "fine");
    w.put("claude-leak", "unsure");
    assert_eq!(w.tries("echo 1", "no"), (false, 1), "it cannot clear");
    assert_eq!(call("checker_trust", "click")["ok"], false);
    assert_eq!(
        call("checker_trust", "yes")["checkers"]["programs"][0]["isTrusted"],
        true
    );
    assert_eq!(w.tries("echo 1", ""), (true, 0), "now it can");
    w.put("program", "bad");
    assert_eq!(w.tries("echo 1", "no"), (false, 1), "and still stop");
    w.put("program", "fine");
    fs::write(&file, "two").unwrap();
    assert_eq!(
        w.tries("echo 1", "no"),
        (false, 1),
        "another file is not trusted"
    );
    let listed = w.call(&json!({ "op": "checkers" }));
    assert_eq!(listed["checkers"]["programs"][0]["isTrusted"], false);
    assert_eq!(
        call("checker_remove", "yes")["checkers"]["programs"],
        json!([])
    );
}

#[test]
fn the_log_is_for_the_person_in_a_terminal() {
    let w = World::with("always");
    assert_eq!(w.tries("echo one", "yes"), (true, 1));
    assert_eq!(w.tries("echo two", "no"), (false, 1));
    let log = || w.call(&json!({ "op": "log" }));
    w.answers(&["yes"]);
    assert_eq!(log()["error"], "not_allowed");
    fs::remove_file(w.path("session")).unwrap();
    for answer in ["no", "click"] {
        w.answers(&[answer]);
        assert_eq!(log()["ok"], false, "{answer}");
    }
    w.answers(&["yes"]);
    let a = log();
    let outcomes: Vec<&str> = a["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, ["approved", "stopped"], "{a}");
    assert_eq!(a["log"][0]["command"], "echo one");
    // As the person reads it. A command cannot steer the terminal.
    assert_eq!(w.tries("echo \u{1b}[2J; false", "yes").1, 1);
    w.answers(&["yes"]);
    let out = w.cmd().args(["log", "2"]).output().unwrap();
    let shown = text(&out.stdout);
    assert!(
        out.status.success() && shown.contains("did not run: DB_URL_a1b2c3"),
        "{shown}"
    );
    assert!(
        shown.contains("echo \\u{1b}[2J; false") && !shown.contains("echo one"),
        "{shown}"
    );
    // A long command is shortened, unless the person asks for all of it. Who asked and where is said once for a run of
    // commands from the same place.
    let twelve: String = (1..=12).map(|n| format!("echo {n}\n")).collect();
    assert!(w.tries(&twelve, "yes").0);
    w.answers(&["yes"]);
    let shown = text(&w.cmd().args(["log", "3"]).output().unwrap().stdout);
    assert!(
        shown.contains("echo 6\n") && !shown.contains("echo 7\n"),
        "{shown}"
    );
    assert!(
        shown.contains("6 more lines are kept. See them: secret-steward log --full"),
        "{shown}"
    );
    assert_eq!(
        shown.matches(" in /").count(),
        2,
        "three commands from two places: {shown}"
    );
    w.answers(&["yes"]);
    let all = text(
        &w.cmd()
            .args(["log", "1", "--full"])
            .output()
            .unwrap()
            .stdout,
    );
    assert!(all.contains("echo 12\n"), "{all}");
    w.answers(&["no"]);
    let out = w.cmd().arg("log").output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty());
    // The person reads this one, not Claude.
    assert_eq!(text(&out.stderr), "secret-steward: You said no.\n");
    w.answers(&["broken"]);
    let out = w.cmd().arg("log").output().unwrap();
    assert!(
        text(&out.stderr).contains("You could not be asked"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn the_window_with_the_secrets_asks_like_everybody_else() {
    let w = World::with_rule("always");
    let out = w.cmd().output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    let shown = || w.read("window");
    assert!(shown().contains(DB) && shown().contains(RULE) && !shown().contains("sealed"));
    let press = |request: Value, answer: &str| {
        let (before, asked) = (shown(), w.asked());
        w.put("window", "");
        w.answers(&[answer]);
        w.put("press", &format!("{request}\n"));
        wait_for(|| !shown().is_empty() && w.read("press").is_empty());
        (before != shown(), w.asked() - asked)
    };
    let looser = json!({ "op": "edit", "name": DB, "by": "person", "level": "open" });
    assert_eq!(
        press(looser.clone(), "click"),
        (false, 1),
        "it takes a touch here too"
    );
    assert_eq!(press(looser, "yes"), (true, 1));
    assert!(shown().contains("\"level\":\"open\""));
    for not_here in [
        json!({ "op": "log" }),
        json!({ "op": "run_once" }),
        json!("x"),
    ] {
        assert_eq!(press(not_here, "yes").1, 0);
        assert!(shown().contains("something unknown"));
    }
    let remove = json!({ "op": "remove", "name": DB, "by": "person" });
    press(remove, "broken");
    assert!(shown().contains("You could not be asked"), "{}", shown());
}

#[test]
fn what_the_person_writes_with_a_no_reaches_claude() {
    let w = World::with("always");
    w.answers(&["say use the staging one"]);
    let message = w.refused(DB, "true");
    assert!(message.contains("use the staging one"), "{message}");
}

#[test]
fn a_new_secret_keeps_the_level_and_the_rules_the_person_chose() {
    let w = World::new();
    w.put("values", &format!("{VALUE}\n"));
    let add = json!({ "op": "add", "base": "db_url", "description": "a fake one", "home": w.root(), "by": "agent", "level": "open",
        "rules": [{ "kind": "block", "text": "no writes" }, { "kind": "ask", "text": "no exports" }] });
    w.answers(&["pick level always"]);
    let s = w.call(&add)["secret"].clone();
    assert_eq!(s["level"], "always", "{s}");
    assert!(s["name"].as_str().unwrap().starts_with("DB_URL_"), "{s}");
    w.put("values", &format!("{VALUE}\n"));
    w.answers(&["tick rules 2"]);
    let s = w.call(&add)["secret"].clone();
    assert_eq!(s["rules"].as_array().unwrap().len(), 1, "{s}");
    assert_eq!(s["rules"][0]["text"], "no exports");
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
    w.answers(&["click"]);
    let added = w.call(&json!({ "op": "rule_add", "name": DB, "by": "agent", "kind": "block", "text": "no writes" }));
    assert_eq!(
        (added["ok"].as_bool(), added["id"].as_u64()),
        (Some(true), Some(1))
    );
    let folder = |op: &str, name: &str| {
        fs::create_dir_all(w.path(name)).unwrap();
        w.answers(&["yes"]);
        w.call(&json!({ "op": op, "name": DB, "by": "person", "workspace": { "root": w.path(name), "mainRoot": null }, "only": "path" }))
    };
    for name in ["kept", "gone"] {
        let a = folder("allow", name);
        assert_eq!(
            (&a["ok"], &a["kind"]),
            (&json!(true), &json!("path")),
            "{a}"
        );
    }
    fs::remove_dir(w.path("gone")).unwrap();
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
    assert_eq!(folder("stop_allowing", "kept")["stopped"], true);
    assert_eq!(folder("stop_allowing", "kept")["stopped"], false);
    assert_eq!(w.call(&json!({ "op": "list" }))["grants"], json!([]));
}

#[test]
fn a_cancelled_or_empty_value_stores_nothing() {
    let w = World::new();
    let add = |base: &str, answer: &str| {
        w.answers(&[answer]);
        w.call(&json!({ "op": "add", "base": base, "description": "d", "home": w.root(), "by": "agent", "level": "session" }))
    };
    assert_eq!(add("DB_URL", "no")["error"], "declined");
    assert_eq!(add("DB_URL", "yes")["ok"], false, "an empty value");
    assert_eq!(w.asked(), 2);
    assert_eq!(add("1", "yes")["error"], "invalid");
    assert_eq!(w.call(&json!({ "op": "nonsense" }))["error"], "invalid");
    assert_eq!(w.asked(), 2, "what cannot be stored is not asked");
    assert_eq!(w.call(&json!({ "op": "list" }))["secrets"], json!([]));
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

/// The name in a terminal is Homebrew's copy, which is never signed. What only the installed copy can do, it hands over.
#[test]
fn homebrews_copy_hands_the_log_and_the_window_to_the_installed_one() {
    let w = World::with("always");
    fs::remove_file(w.path("session")).unwrap();
    w.put("homebrew", "");
    w.answers(&["yes"]);
    let out = w.cmd().arg("log").output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("No command has used a secret yet."));
    let out = w.cmd().output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(w.read("window").contains(DB));
    // Nothing installed: it says so, and does not send the person to a setup that already ran.
    w.put("not-installed", "");
    let out = w.cmd().arg("log").output().unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out.stderr).contains("Not installed yet. Run: secret-steward setup"),
        "{}",
        text(&out.stderr)
    );
    // An installed copy that is not signed either does not hand over to itself for ever.
    fs::remove_file(w.path("not-installed")).unwrap();
    w.put("unsigned", "");
    let out = w.cmd().arg("log").output().unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out.stderr).contains("The helper is not signed"),
        "{}",
        text(&out.stderr)
    );
}

/// A checker's key is typed in the helper's box, started from the terminal too, for the checker it names (D105).
#[test]
fn a_checkers_key_is_asked_for_from_the_terminal_by_its_name() {
    let w = World::with("open");
    fs::remove_file(w.path("session")).unwrap();
    let out = w.cmd().args(["checker", "key", "other"]).output().unwrap();
    assert!(!out.status.success());
    assert!(
        text(&out.stderr).contains("secret-steward checker key jev"),
        "{}",
        text(&out.stderr)
    );
    w.put("values", "a-fake-jev-key-456\n");
    w.answers(&["yes"]);
    let out = w.cmd().args(["checker", "key", "jev"]).output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("Jev"), "{}", text(&out.stdout));
    assert!(!text(&out.stdout).contains("a-fake-jev-key-456"));
    assert_eq!(
        w.call(&json!({ "op": "checkers" }))["checkers"]["jev"],
        true
    );
    w.answers(&["no"]);
    let out = w.cmd().args(["checker", "key", "jev"]).output().unwrap();
    assert!(!out.status.success());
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
fn both_answers_a_session_starts_from_say_the_protocol() {
    let w = World::with("open");
    for op in ["status", "list"] {
        assert_eq!(w.call(&json!({ "op": op }))["protocol"], json!(2), "{op}");
    }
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
        let mut child = start_call(&mut w.cmd(), &json!({ "op": op }));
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

/// The helper checks what the text of a command says. What the caller's environment adds to it is not checked.
#[test]
fn the_environment_of_the_caller_changes_no_folder_and_no_program() {
    let w = World::with("open");
    let bad = w.path("bad");
    fs::create_dir(&bad).unwrap();
    fs::write(bad.join("x.sh"), "echo bad").unwrap();
    fs::write(w.path("x.sh"), "echo good").unwrap();
    fs::create_dir(bad.join("sub")).unwrap();
    fs::create_dir(w.root().join("sub")).unwrap();
    for shell in ["/bin/zsh", "/bin/bash"] {
        let out = w
            .cmd()
            .args(["run", "--ticket", &"a".repeat(32), "--names", DB, "--root"])
            .arg(w.root())
            .args([
                "--",
                "ls / >/dev/null; sh ~/x.sh; cd sub && pwd; true $DB_URL_a1b2c3",
            ])
            .current_dir(w.root())
            .env("SHELL", shell)
            .env("HOME", &bad)
            .env("CDPATH", &bad)
            .env("BASH_FUNC_ls%%", "() { echo bad; }")
            .output()
            .unwrap();
        let shown = text(&out.stdout);
        assert!(
            shown.starts_with("good\n") && !shown.contains("bad"),
            "{shell}: {shown}{}",
            text(&out.stderr)
        );
    }
}

/// Another program of the user can put anything in place of the log. It may cost the log, never the work.
#[test]
fn a_log_that_is_no_file_stops_nothing() {
    let w = World::with("open");
    let log = w.path("log");
    let made = Command::new("mkfifo").arg(&log).status().unwrap();
    assert!(made.success());
    assert!(w.run("true").status.success());
    fs::remove_file(&log).unwrap();
    std::os::unix::fs::symlink("/dev/zero", &log).unwrap();
    assert!(w.run("true").status.success());
}

#[test]
fn a_checker_that_is_added_sees_a_command_that_was_known() {
    let w = World::with("open");
    assert_eq!(w.tries("echo known", ""), (true, 0));
    fs::write(w.path("mine"), "x").unwrap();
    w.answers(&["yes"]);
    w.call(&json!({ "op": "checker_add", "name": "mine", "path": w.path("mine") }));
    w.put("program", "bad");
    assert_eq!(w.tries("echo known", "no"), (false, 1));
}

#[test]
fn a_rule_takes_a_click_also_from_the_person() {
    let w = World::with("open");
    let add = || {
        w.call(&json!({ "op": "rule_add", "name": DB, "by": "person", "kind": "ask", "text": "no pipes" }))
    };
    w.answers(&["no"]);
    assert_eq!(add()["error"], "declined");
    w.answers(&["click"]);
    assert_eq!(add()["ok"], true);
}

/// A window that opens anyway says what nobody read.
#[test]
fn a_touch_is_asked_for_with_the_scripts_that_were_not_read() {
    let w = World::with("always");
    fs::write(w.root().join("go.sh"), "echo").unwrap();
    assert_eq!(w.tries("sh go.sh", "yes"), (true, 1));
    assert!(w.read("asked").contains("Not read"), "{}", w.read("asked"));
}

/// The hand-over to the checking program, with a stand-in for it. Its folder's name has a space, as the real one.
#[test]
fn the_checking_program_gets_a_job_an_empty_folder_and_no_environment() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let below = dir.path().join("with a space");
    fs::create_dir(&below).unwrap();
    let program = dir.path().join("checker");
    let ask = |script: &str| {
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let job = serde_json::from_value(
            json!({ "ask": { "checker": { "llm": { "claude": { "model": "m" } } }, "topic": "leak", "home": "/h",
            "case": { "v": 1, "command": "made up", "secrets": [], "rules": [], "files": [] } } }),
        );
        secret_steward::looking::ask_program::<steward_check::job::Reply>(
            &program,
            &below,
            &job.unwrap(),
        )
    };
    let reply = ask("grep -q 'made up' && printf '{\"answer\":{\"Ok\":{\"why\":\"%s %s %s\"}},\"sha256\":null}' \"$(ls | wc -l | tr -d ' ')\" \"$#\" \"${HOME-none}\"").unwrap();
    assert_eq!(reply.answer.unwrap().why.unwrap(), "0 0 none");
    for script in ["exit 1", "echo", "echo '{}'", "kill -9 $$"] {
        assert!(ask(script).is_err(), "{script}");
    }
    assert_eq!(
        fs::read_dir(&below).unwrap().count(),
        0,
        "a folder was left"
    );
}

/// The program that reads commands can hang on one. It is ended, and the window says that nobody read the command.
#[test]
fn a_command_that_nobody_can_read_is_said_and_holds_nothing_up() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("checker");
    fs::write(&program, "#!/bin/sh\nexec sleep 60\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let of =
        serde_json::from_value(json!({ "plan": { "command": "x", "folder": "/w", "home": "/h" } }));
    let began = Instant::now();
    let plan = secret_steward::looking::ask_program::<Vec<steward_check::files::Planned>>(
        &program,
        dir.path(),
        &of.unwrap(),
    );
    assert!(plan.unwrap_err().contains("too long"));
    assert!(began.elapsed() < Duration::from_secs(5));

    // Asked at every level: what was not found was never shown to a checker (rule 6). Another program can stop it.
    for level in ["always", "open"] {
        let w = World::with(level);
        w.put("no-plan", "");
        assert_eq!(w.tries("echo a", "yes"), (true, 1), "{level}");
        assert!(w.read("asked").contains("which scripts it runs"), "{level}");
    }
}
