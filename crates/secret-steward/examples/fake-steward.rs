//! The program with a fake person, lock, store and session, for the process tests. It is never shipped.
//!
//! Everything is a file in `$FAKE_STEWARD_DIR`: `answers` (one reaction per line), `asked` (every request text),
//! `session` (the session every caller belongs to; none when missing), `values` (typed values, one per line),
//! `jev`, `claude-leak`, `claude-rules`, `program` (what each checker says), `cases` (what they got), `no-plan` (nobody can read a command), `suffixes` (the ends of the next names),
//! `ahead` (seconds the clock runs ahead), `lock-screen` (locks once), `dead` (the session ended), `unsigned`,
//! `homebrew` (this copy is not signed, the installed one is),
//! `stranger` (the other side of every socket is another program).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    env, fs,
    io::{self, Write as _},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Command, ExitCode},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use secret_steward::{
    host::{Host, Peer},
    looking::{SealedLog, fingerprint},
};
use steward_check::{
    case::{Answer as Checked, Says, Topic},
    files::Planned,
    job::{Checker, Job, Read, Reply},
};
use steward_checker::plan::plan_with;
use steward_core::{
    model::{CheckersView, Data, Grant, Session, View},
    plug::{Answer, Approver, AskError, Clock, Proof, Random, Store, StoreError},
    question::{Needs, Part},
    request::Request,
    service::Ports,
};
use steward_testkit::fakes::{FakeLock, as_offered, honest};

fn dir() -> PathBuf {
    env::var_os("FAKE_STEWARD_DIR")
        .expect("FAKE_STEWARD_DIR")
        .into()
}

fn read(name: &str) -> Option<String> {
    fs::read_to_string(dir().join(name)).ok()
}

/// Takes the first line of a file away.
fn next_line(name: &str) -> Option<String> {
    let text = read(name)?;
    let (line, rest) = text.split_once('\n')?;
    fs::write(dir().join(name), rest).unwrap();
    Some(line.to_owned())
}

#[derive(Debug)]
struct Fake;

impl Clock for Fake {
    fn now(&self) -> u64 {
        let ahead: u64 = read("ahead")
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + ahead
    }
}

impl Random for Fake {
    fn fill(&self, out: &mut [u8]) -> Result<(), StoreError> {
        getrandom::fill(out).map_err(|e| StoreError(e.to_string()))?;
        // Six bytes are the end of a name: a test that needs to know it writes it down first.
        if let (6, Some(end)) = (out.len(), next_line("suffixes")) {
            const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz0123456789";
            for (byte, c) in out.iter_mut().zip(end.chars()) {
                *byte = u8::try_from(ALPHABET.find(c).unwrap()).unwrap();
            }
        }
        Ok(())
    }
}

impl Store for Fake {
    fn load(&self) -> Result<Data, StoreError> {
        match fs::read(dir().join("store.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| StoreError(e.to_string())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Data::default()),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }
    fn save(&self, data: &Data) -> Result<(), StoreError> {
        fs::write(dir().join("store.json"), serde_json::to_vec(data).unwrap())
            .map_err(|e| StoreError(e.to_string()))
    }
}

impl Approver for Fake {
    fn ask(&self, request: &Request, _: usize) -> Result<Answer, AskError> {
        let mut asked = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(dir().join("asked"))
            .unwrap();
        writeln!(asked, "{}\n---", request.text()).unwrap();
        let line = next_line("answers").unwrap_or_default();
        let question = request.question();
        let asks_value = question
            .parts
            .iter()
            .any(|p| matches!(p, Part::Value { .. }));
        let value = if asks_value {
            next_line("values").unwrap_or_default()
        } else {
            String::new()
        };
        let mut filled = as_offered(question, value.as_bytes());
        let mut hash = request.hash();
        let mut proof = honest(request, "mac");
        match line.split_once(' ').unwrap_or((&line, "")) {
            ("yes", "") => {}
            ("yes", "with passkey") => proof = honest(request, "passkey"),
            ("yes", "to another text") => hash[0] ^= 1,
            ("click", _) => proof = Proof::Click,
            // `pick level open`, `tick rules 1,2`
            ("pick", what) => {
                let (id, choice) = what.split_once(' ').unwrap();
                filled.picks.insert(id.into(), choice.into());
            }
            ("tick", what) => {
                let (id, ticks) = what.split_once(' ').unwrap_or((what, ""));
                let ticks = ticks.split(',').filter(|t| !t.is_empty());
                filled
                    .ticks
                    .insert(id.into(), ticks.map(Into::into).collect());
            }
            ("say", words) => {
                return Ok(Answer::No {
                    words: Some(words.into()),
                });
            }
            ("silence", _) => return Err(AskError::Timeout),
            ("broken", _) => return Err(AskError::Unavailable("broken on purpose".into())),
            _ => return Ok(Answer::No { words: None }),
        }
        Ok(Answer::Yes {
            request: hash,
            filled,
            proof,
        })
    }
    fn strongest(&self) -> Needs {
        Needs::Touch
    }
}

impl Host for Fake {
    fn ports(&self) -> Ports {
        Ports {
            clock: Arc::new(Fake),
            random: Arc::new(Fake),
            store: Arc::new(Fake),
            log: Arc::new(SealedLog(dir().join("log"))),
            places: vec![Arc::new(Fake)],
            page: None,
            locks: vec![
                Arc::new(FakeLock::new("mac")),
                Arc::new(FakeLock::new("passkey")),
            ],
        }
    }
    fn peer(&self, _: &UnixStream) -> Option<Peer> {
        let session = read("session")
            .and_then(|t| t.trim().parse().ok())
            .map(|pid| Session { pid, started: 1 });
        read("stranger").is_none().then_some(Peer { session })
    }
    fn is_alive(&self, _: Session) -> bool {
        read("dead").is_none()
    }
    fn is_signed(&self) -> bool {
        let is_homebrew =
            read("homebrew").is_some() && env::var_os(secret_steward::cli::HANDED).is_none();
        read("unsigned").is_none() && !is_homebrew
    }
    /// Each checker says what its file says, about the leak, every rule and the host alike: `fine` when there is none.
    /// `fail`: it breaks. Anything else is its whole answer.
    fn check(&self, job: &Job) -> Result<Reply, String> {
        let (file, sha256) = match (&job.checker, job.topic) {
            (_, Topic::Does) => {
                return Ok(Reply {
                    answer: Ok(Checked {
                        does: Some("Does a made-up thing.".to_owned()),
                        ..Checked::default()
                    }),
                    sha256: None,
                });
            }
            (Checker::FirstLayer(_), _) => ("jev", None),
            (Checker::Llm(_), Topic::Leak) => ("claude-leak", None),
            (Checker::Llm(_), _) => ("claude-rules", None),
            (Checker::Program { path }, _) => ("program", fingerprint(path)),
        };
        let mut cases = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(dir().join("cases"))
            .unwrap();
        let case = serde_json::to_string(&job.case).unwrap();
        cases
            .write_all(format!("{file} {case}\n").as_bytes())
            .unwrap();
        let word = read(file).unwrap_or_else(|| "fine".into());
        let says = match word.trim() {
            "fine" => Says::Fine,
            "bad" => Says::Bad,
            "unsure" => Says::Unsure,
            "fail" => return Err("broken on purpose".into()),
            whole => {
                let answer = serde_json::from_str(whole).map_err(|e| e.to_string());
                return Ok(Reply { answer, sha256 });
            }
        };
        let rules = job.case.rules.iter().map(|r| (r.key.clone(), says));
        Ok(Reply {
            answer: Ok(Checked {
                leak: Some(says),
                foreign: Some(says),
                rules: rules.collect(),
                ..Checked::default()
            }),
            sha256,
        })
    }
    fn plan(&self, of: &Read) -> Result<Vec<Planned>, String> {
        if read("no-plan").is_some() {
            return Err("it took too long".into());
        }
        Ok(plan_with(&of.command, &of.folder, &of.home, &of.recipes))
    }
    fn store_exists(&self) -> bool {
        dir().join("store.json").exists()
    }
    fn home(&self) -> PathBuf {
        dir()
    }
    fn data_dir(&self) -> PathBuf {
        dir().join("data")
    }
    fn program(&self) -> io::Result<Command> {
        env::current_exe().map(Command::new)
    }
    fn installed(&self) -> Command {
        if read("not-installed").is_some() {
            return Command::new(dir().join("no-such-program"));
        }
        Command::new(env::current_exe().unwrap())
    }
    fn downloaded(&self) -> Vec<PathBuf> {
        vec![dir().join("homebrew.json")]
    }
    /// `window`: what it shows. `press`: a request the person makes in it.
    fn show_secrets(
        &self,
        secrets: &[View],
        grants: &[Grant],
        checkers: &CheckersView,
        why: Option<&str>,
        _: bool,
        act: fn(String),
    ) -> bool {
        let state = serde_json::json!({ "secrets": secrets, "grants": grants, "checkers": checkers, "message": why });
        fs::write(dir().join("window"), state.to_string()).unwrap();
        *PRESSED.lock().unwrap() = Some(act);
        true
    }
    fn is_showing_secrets(&self) -> bool {
        false
    }
    fn main_loop(&self, locked: extern "C" fn()) {
        // A test folder that is gone ends the agent too.
        while dir().exists() {
            if fs::remove_file(dir().join("lock-screen")).is_ok() {
                locked();
                fs::write(dir().join("screen-locked"), "").unwrap();
            }
            if let (Some(act), Some(request)) = (*PRESSED.lock().unwrap(), next_line("press")) {
                act(request);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

static PRESSED: Mutex<Option<fn(String)>> = Mutex::new(None);

fn main() -> ExitCode {
    secret_steward::cli::main(Arc::new(Fake))
}
