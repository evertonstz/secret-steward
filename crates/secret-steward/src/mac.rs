use std::{
    env, io,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use steward_core::{
    Code, Fail, Secret,
    model::Session,
    plug::{Clock, Random, StoreError},
    service::Ports,
};
use steward_mac::{EnclaveLock, MacWindow, NoValue};
use steward_store::KeychainStore;

use crate::host::{Host, Peer};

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
            approver: Arc::new(MacWindow),
            locks: vec![Arc::new(EnclaveLock)],
        }
    }

    fn peer(&self, socket: &UnixStream) -> Option<Peer> {
        let pid = steward_mac::trusted_peer(socket)?;
        Some(Peer {
            pid,
            session: steward_mac::session_of(pid),
        })
    }

    fn is_alive(&self, session: Session) -> bool {
        steward_mac::is_alive(session)
    }

    fn is_signed(&self) -> bool {
        steward_mac::is_signed()
    }

    fn type_value(&self, title: &str, subtitle: &str, seconds: u32) -> Result<Secret, Fail> {
        steward_mac::type_value(title, subtitle, seconds).map_err(|e| match e {
            NoValue::Cancelled => Fail::new(Code::Declined, "The person cancelled."),
            NoValue::Timeout => Fail::new(Code::Timeout, "Nobody typed a value in time."),
            NoValue::Unavailable => Fail::new(Code::Unavailable, "No window can be shown now."),
        })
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
        env::current_exe().map(Command::new)
    }

    fn installed(&self) -> Command {
        Command::new(format!("{}/bin/secret-steward", crate::setup::INSTALLED))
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

    fn main_loop(&self, locked: extern "C" fn()) {
        steward_mac::run_windows(locked);
    }
}
