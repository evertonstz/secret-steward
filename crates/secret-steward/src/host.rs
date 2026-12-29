use std::{fmt::Debug, os::unix::net::UnixStream, path::PathBuf, process::Command, sync::Arc};

use steward_check::{
    files::Planned,
    job::{Job, Read, Reply},
};
use steward_core::{
    model::{CheckersView, Grant, Session, View},
    service::Ports,
};

/// The other side of a socket, once it is known to be this same signed program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    /// The Claude Code session that started it, if one did.
    pub session: Option<Session>,
}

/// What the program needs from the machine. One real (`mac.rs`), one fake for tests (`examples/fake-steward.rs`).
pub trait Host: Send + Sync + Debug + 'static {
    fn ports(&self) -> Ports;
    /// The localhost page, if this helper has one. It reaches the store's passkeys through `passkeys`.
    fn page(&self, passkeys: Arc<dyn steward_web::Passkeys>) -> Option<Arc<steward_web::WebPlace>> {
        let _ = passkeys;
        None
    }
    /// `None`: the other side is not this program, so nothing is sent or answered.
    fn peer(&self, socket: &UnixStream) -> Option<Peer>;
    fn is_alive(&self, session: Session) -> bool;
    fn is_signed(&self) -> bool;
    /// Asks one checker about one command, in a program of its own.
    fn check(&self, job: &Job) -> Result<Reply, String>;
    /// Which scripts a command runs, found by the same program.
    fn plan(&self, of: &Read) -> Result<Vec<Planned>, String>;
    /// Whether a store is kept already, found without reading it. When that cannot be told: `true`.
    fn store_exists(&self) -> bool;
    /// The user's home folder. Never from `HOME`, which the caller can set.
    fn home(&self) -> PathBuf;
    fn data_dir(&self) -> PathBuf;
    /// This program, to start it again.
    fn program(&self) -> std::io::Result<Command>;
    /// The program that `setup` installed, to ask it something. It may not be there.
    fn installed(&self) -> Command;
    /// Where Homebrew may have put the manifest of the plugin, with the version it downloaded.
    fn downloaded(&self) -> Vec<PathBuf>;
    /// Shows the window with the secrets, or what changed in it. `why`: why the last change was not made. `opens`: bring it
    /// up. `act` gets each request the person makes there, as JSON. It must not wait.
    fn show_secrets(
        &self,
        secrets: &[View],
        grants: &[Grant],
        checkers: &CheckersView,
        why: Option<&str>,
        opens: bool,
        act: fn(String),
    ) -> bool;
    fn is_showing_secrets(&self) -> bool;
    /// Runs the windows on the main thread and never returns. Calls `locked` when the screen locks.
    fn main_loop(&self, locked: extern "C" fn());
}
