//! The program with a fake person, lock, store and session, for the process tests. It is never shipped.
//!
//! Everything is a file in `$FAKE_STEWARD_DIR`: `answers` (one reaction per line), `asked` (every request text),
//! `session` (the session every caller belongs to; none when missing), `values` (typed values, one per line),
//! `ahead` (seconds the clock runs ahead), `lock-screen` (locks once), `dead` (the session ended), `unsigned`,
//! `stranger` (the other side of every socket is another program).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    env, fs,
    io::{self, Write as _},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Command, ExitCode},
    sync::Arc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use secret_steward::host::{Host, Peer};
use steward_core::{
    Code, Fail, Secret,
    model::{Data, Session},
    plug::{Answer, Approver, AskError, Clock, Random, Store, StoreError},
    request::Request,
    service::Ports,
};
use steward_testkit::fakes::{FakeLock, proof};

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
        getrandom::fill(out).map_err(|e| StoreError(e.to_string()))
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
    fn ask(&self, request: &Request) -> Result<Answer, AskError> {
        let mut asked = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(dir().join("asked"))
            .unwrap();
        writeln!(asked, "{}\n---", request.text()).unwrap();
        let yes = |lock: &str, hash: [u8; 32]| {
            Ok(Answer::Yes {
                request: hash,
                lock: lock.into(),
                proof: proof(lock, &hash),
            })
        };
        match next_line("answers").as_deref() {
            Some("yes") => yes("mac", request.hash()),
            Some("yes with passkey") => yes("passkey", request.hash()),
            Some("yes to another text") => {
                let mut hash = request.hash();
                hash[0] ^= 1;
                yes("mac", hash)
            }
            Some("silence") => Err(AskError::Timeout),
            Some("broken") => Err(AskError::Unavailable("broken on purpose".into())),
            _ => Ok(Answer::No),
        }
    }
}

impl Host for Fake {
    fn ports(&self) -> Ports {
        Ports {
            clock: Arc::new(Fake),
            random: Arc::new(Fake),
            store: Arc::new(Fake),
            approver: Arc::new(Fake),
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
        read("stranger")
            .is_none()
            .then_some(Peer { pid: 1, session })
    }
    fn is_alive(&self, _: Session) -> bool {
        read("dead").is_none()
    }
    fn is_signed(&self) -> bool {
        read("unsigned").is_none()
    }
    fn type_value(&self, _: &str, _: &str, _: u32) -> Result<Secret, Fail> {
        next_line("values")
            .map(|v| Secret::new(v.into_bytes()))
            .ok_or_else(|| Fail::new(Code::Declined, "The person cancelled."))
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
    fn main_loop(&self, locked: extern "C" fn()) {
        // A test folder that is gone ends the agent too.
        while dir().exists() {
            if fs::remove_file(dir().join("lock-screen")).is_ok() {
                locked();
                fs::write(dir().join("screen-locked"), "").unwrap();
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn main() -> ExitCode {
    secret_steward::cli::main(Arc::new(Fake))
}
