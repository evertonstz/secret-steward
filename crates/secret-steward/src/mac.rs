use std::{
    env, io,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use steward_check::{
    files::Planned,
    job::{Job, Read, Reply, Request},
};
use steward_core::{
    model::{CheckersView, Grant, Session, View},
    plug::{Clock, Random, StoreError},
    service::Ports,
};
use steward_mac::{EnclaveLock, MacWindow};
use steward_store::KeychainStore;

use crate::{
    host::{Host, Peer},
    looking::{SealedLog, ask_program},
    setup,
};

#[derive(Debug)]
struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

#[derive(Debug)]
struct SystemRandom;

impl Random for SystemRandom {
    fn fill(&self, out: &mut [u8]) -> Result<(), StoreError> {
        getrandom::fill(out).map_err(|e| StoreError(e.to_string()))
    }
}

/// Nothing can be kept in a folder that is not there: without a home there are no secrets.
fn home() -> PathBuf {
    steward_mac::home().unwrap_or_else(|| PathBuf::from("/var/empty"))
}

fn store() -> KeychainStore {
    KeychainStore::of_login(&home())
}

#[derive(Debug)]
pub struct MacHost;

impl Host for MacHost {
    fn ports(&self) -> Ports {
        Ports {
            clock: Arc::new(SystemClock),
            random: Arc::new(SystemRandom),
            store: Arc::new(store()),
            log: Arc::new(SealedLog(self.data_dir().join("log"))),
            places: vec![Arc::new(MacWindow)],
            page: None,
            locks: vec![Arc::new(EnclaveLock)],
        }
    }

    fn page(&self, passkeys: Arc<dyn steward_web::Passkeys>) -> Option<Arc<steward_web::WebPlace>> {
        Some(Arc::new(steward_web::WebPlace::new(
            steward_web::Reach::LOOPBACK,
            Arc::new(SystemClock),
            Arc::new(SystemRandom),
            passkeys,
        )))
    }

    fn peer(&self, socket: &UnixStream) -> Option<Peer> {
        let pid = steward_mac::trusted_peer(socket)?;
        Some(Peer {
            session: steward_mac::session_of(pid),
        })
    }

    fn is_alive(&self, session: Session) -> bool {
        steward_mac::is_alive(session)
    }

    fn is_signed(&self) -> bool {
        steward_mac::is_signed()
    }

    fn check(&self, job: &Job) -> Result<Reply, String> {
        let request = Request::Ask(Box::new(job.clone()));
        ask_program(&setup::checker(), &self.data_dir(), &request)
    }

    fn plan(&self, of: &Read) -> Result<Vec<Planned>, String> {
        ask_program(
            &setup::checker(),
            &self.data_dir(),
            &Request::Plan(of.clone()),
        )
    }

    fn store_exists(&self) -> bool {
        store().exists().unwrap_or(true)
    }

    fn data_dir(&self) -> PathBuf {
        home().join("Library/Application Support/secret-steward")
    }

    fn home(&self) -> PathBuf {
        home()
    }

    fn program(&self) -> io::Result<Command> {
        // Links resolved: the agent it starts is the file itself.
        env::current_exe()?.canonicalize().map(Command::new)
    }

    fn installed(&self) -> Command {
        Command::new(setup::program())
    }

    fn downloaded(&self) -> Vec<PathBuf> {
        ["/opt/homebrew", "/usr/local"]
            .map(|prefix| {
                PathBuf::from(prefix).join(
                    "opt/secret-steward/share/secret-steward/plugin/.claude-plugin/plugin.json",
                )
            })
            .into()
    }

    fn show_secrets(
        &self,
        secrets: &[View],
        grants: &[Grant],
        checkers: &CheckersView,
        why: Option<&str>,
        opens: bool,
        act: fn(String),
    ) -> bool {
        steward_mac::show_secrets(secrets, grants, checkers, why, opens, act)
    }

    fn is_showing_secrets(&self) -> bool {
        steward_mac::is_showing_secrets()
    }

    fn main_loop(&self, locked: extern "C" fn()) {
        steward_mac::run_windows(locked);
    }
}
