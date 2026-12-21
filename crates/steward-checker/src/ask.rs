use std::{fs, path::PathBuf, time::Duration};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use steward_check::{
    case::{Answer, Case, Topic},
    claude,
    files::CHECKER_BYTES_MAX,
    jev,
    job::{Checker, Job, Reply},
};

use crate::child::start;

const JEV_TIME: Duration = Duration::from_secs(4);
const CLAUDE_TIME: Duration = Duration::from_secs(20);
const DOES_TIME: Duration = Duration::from_secs(7);
const PROGRAM_TIME: Duration = Duration::from_secs(20);

const PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

pub fn ask(job: &Job) -> Reply {
    let (answer, sha256) = match &job.checker {
        Checker::Jev { key } => (ask_jev(key, &job.case), None),
        Checker::Claude { model } => (ask_claude(model, job), None),
        Checker::Program { path } => ask_program(path, job),
    };
    Reply { answer, sha256 }
}

/// A value in a configuration file of curl.
///
/// Ours: crates.io has no crate that writes this format (searched 2026-12-21), and the `curl` crate is libcurl itself.
/// `serde_json` escapes some characters as `\u001f`, which curl reads as `u001f`: it knows only `\\ \" \t \n \r \v`.
fn in_quotes(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The system's curl, so that this program needs no network code. Key and body go through standard input: arguments can be
/// read by every program of the user.
fn ask_jev(key: &str, case: &Case) -> Result<Answer, String> {
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic() && c != '"') {
        return Err("Jev's key has a character that no key has".to_owned());
    }
    let body = jev::request(case).map_err(|e| e.to_string())?;
    let config = format!(
        "url = {}\nheader = {}\nheader = \"content-type: application/json\"\ndata-raw = {}\nwrite-out = \"\\n%{{http_code}}\"\n",
        in_quotes(jev::URL),
        in_quotes(&format!("authorization: Bearer {key}")),
        in_quotes(&body),
    );
    let out = start(
        "/usr/bin/curl",
        &[
            "-q",
            "--silent",
            "--proto",
            "=https",
            "--max-time",
            "4",
            "--config",
            "-",
        ],
        &[("PATH", PATH)],
        JEV_TIME + Duration::from_millis(500),
    )?
    .finish(config.into_bytes())
    .map_err(|e| format!("Jev cannot be reached: {e}"))?;
    let (body, code) = out.rsplit_once('\n').ok_or("Jev gave no answer")?;
    if code != "200" {
        return Err(format!("Jev answered {code}"));
    }
    jev::read(body, case)
}

/// What the installed Claude Code is signed with.
const ANTHROPIC: &str = "=anchor apple generic and identifier \"com.anthropic.claude-code\" and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";

fn find_claude(home: &str) -> Result<PathBuf, String> {
    [
        &format!("{home}/.local/bin/claude"),
        "/opt/homebrew/bin/claude",
        "/usr/local/bin/claude",
        &format!("{home}/.claude/local/claude"),
    ]
    .iter()
    .find_map(|p| fs::canonicalize(p).ok())
    .ok_or_else(|| "Claude Code was not found".to_owned())
}

/// The person's own Claude Code as one bare question to a model: no tools, no servers, no settings, no skills, no hooks, no
/// memory, no saved session, and a system prompt of ours (D78, D90).
fn ask_claude(model: &str, job: &Job) -> Result<Answer, String> {
    let path = find_claude(&job.home)?;
    let program = path.to_string_lossy();
    let user = start("/usr/bin/id", &["-un"], &[], Duration::from_secs(2))?.finish(Vec::new())?;
    let folder = std::env::current_dir().map_err(|e| e.to_string())?;
    let time = if job.topic == Topic::Does {
        DOES_TIME
    } else {
        CLAUDE_TIME
    };
    #[rustfmt::skip]
    let args = [
        "-p", "--model", model, "--effort", "low",
        "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--system-prompt", claude::system(job.topic),
        "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--settings", "{\"disableAllHooks\":true}",
        "--disable-slash-commands", "--no-chrome", "--safe-mode", "--no-session-persistence",
    ];
    let env = [
        ("HOME", job.home.as_str()),
        ("USER", user.trim()),
        ("LOGNAME", user.trim()),
        ("TMPDIR", &folder.to_string_lossy()),
        ("PATH", "/usr/bin:/bin"),
        ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        // Our own plugin is managed, so it loads here too. It must not check the check.
        ("SECRET_STEWARD_CHECK", "1"),
    ];
    let claude = start(&program, &args, &env, time)?;
    // It loads while its signature is checked, and hears nothing before that. The process is checked and not its file: a
    // file can be swapped between the two, and swapped back.
    // `codesign` takes a number for a process unless a file has that name; it runs in `/`, where nobody can put one.
    let process = claude.id().to_string();
    start(
        "/usr/bin/codesign",
        &["--verify", "-R", ANTHROPIC, &process],
        &[],
        CLAUDE_TIME,
    )?
    .finish(Vec::new())
    .map_err(|_| "the installed Claude Code is not signed by Anthropic".to_owned())?;
    let message = json!({ "type": "user", "message": { "role": "user", "content": claude::prompt(job.topic, &job.case) } });
    let out = claude
        .finish(format!("{message}\n").into_bytes())
        .map_err(|e| format!("Claude Code gave no answer: {e}"))?;
    let result = out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .rfind(|e| e["type"] == "result")
        .ok_or("Claude Code gave no answer")?;
    match (&result["is_error"], result["result"].as_str()) {
        (Value::Bool(false), Some(text)) => claude::read(job.topic, text, &job.case),
        _ => Err("Claude Code answered with an error".to_owned()),
    }
}

fn fingerprint(path: &str) -> Result<String, String> {
    let m = fs::metadata(path).map_err(|_| "its file is gone".to_owned())?;
    if !m.is_file() || m.len() > CHECKER_BYTES_MAX {
        return Err("it is not a program".to_owned());
    }
    let bytes = fs::read(path).map_err(|_| "its file cannot be read".to_owned())?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// A program of the person's own: the case on standard input, an [`Answer`] on standard output.
fn ask_program(path: &str, job: &Job) -> (Result<Answer, String>, Option<String>) {
    let before = match fingerprint(path) {
        Ok(f) => f,
        Err(e) => return (Err(e), None),
    };
    let answer = || {
        let case = serde_json::to_vec(&job.case).map_err(|e| e.to_string())?;
        let path_of_programs = format!("{PATH}:/opt/homebrew/bin:/usr/local/bin");
        let env = [("HOME", job.home.as_str()), ("PATH", &path_of_programs)];
        let out = start(path, &[], &env, PROGRAM_TIME)?.finish(case)?;
        serde_json::from_str(&out).map_err(|_| "its answer cannot be read".to_owned())
    };
    let answer = answer();
    let after = fingerprint(path).ok();
    (answer, after.filter(|a| *a == before))
}
