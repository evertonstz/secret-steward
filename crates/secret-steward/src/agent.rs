//! The background program of one user. It alone reads the store, shows windows and holds open values.

use std::{
    fs::{self, File},
    os::unix::{
        fs::{DirBuilderExt as _, PermissionsExt as _},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use steward_core::{
    Code, Fail,
    model::{Grant, View},
    service::{Edit, Edited, NewSecret, RunAsk, Service},
};
use zeroize::Zeroizing;

use crate::{
    host::{Host, Peer},
    looking::{Looking, fingerprint},
    page::ServicePasskeys,
    update,
    wire::{self, Allowed, Body, Call, Line, PROTOCOL, RunMessage},
    workspace,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// With nothing open and nobody calling, the agent ends after this long.
const IDLE: Duration = Duration::from_mins(10);
const SWEEP: Duration = Duration::from_secs(5);
/// The wall clock ran this much further than the uptime clock between two sweeps: the Mac slept.
const SLEPT: Duration = Duration::from_secs(30);

/// Whether the Mac slept between two looks. On macOS `Instant` counts only time awake (`CLOCK_UPTIME_RAW`) and the wall
/// clock counts it all; a wall clock set forward by hand reads as a sleep too, which only costs the page's pairings.
fn slept(wall: Duration, awake: Duration) -> bool {
    wall.saturating_sub(awake) > SLEPT
}

pub fn socket_path(dir: &Path) -> PathBuf {
    dir.join("agent.sock")
}

/// Creates the program's folder, closed to other users.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

#[derive(Debug)]
struct Agent {
    host: Arc<dyn Host>,
    service: Arc<Service>,
    page: Option<Arc<steward_web::WebPlace>>,
    looking: Looking,
    busy: AtomicUsize,
    last: Mutex<Instant>,
}

static AGENT: OnceLock<Arc<Agent>> = OnceLock::new();

extern "C" fn screen_locked() {
    if let Some(a) = AGENT.get() {
        a.service.lock_all();
    }
}

/// A request the person made in the window with the secrets. It is one like any other: the helper asks about it.
fn pressed(request: String) {
    let Some(agent) = AGENT.get() else { return };
    thread::spawn(move || {
        agent.busy.fetch_add(1, Ordering::SeqCst);
        let _busy = Busy(agent);
        let done = match serde_json::from_str(&request) {
            // Neither is for a window: the log is read in a terminal (D99), and the other is about a session.
            Ok(Call::Log | Call::RunOnce | Call::Window) | Err(_) => {
                Err(Fail::invalid("The window asked for something unknown."))
            }
            Ok(call) => agent.call(call, Peer { session: None }),
        };
        let why = done
            .err()
            .filter(|f| f.code != Code::Declined)
            .map(wire::to_person);
        let _ = agent.show(false, why.as_ref().map(|f| f.message.as_str()));
    });
}

/// Runs the agent until it is idle. Returns at once when another one is running.
pub fn run(host: &Arc<dyn Host>) -> std::io::Result<()> {
    let dir = host.data_dir();
    private_dir(&dir)?;
    let only = File::create(dir.join("agent.lock"))?;
    if only.try_lock().is_err() {
        return Ok(());
    }
    let path = socket_path(&dir);
    // Holding the lock file: whatever socket is there belongs to nobody.
    let _ = fs::remove_file(&path);
    forget_old_folders(&dir);
    let listener = UnixListener::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let passkeys = Arc::new(ServicePasskeys::default());
    let page = host.page(passkeys.clone());
    let mut ports = host.ports();
    ports.page = page
        .clone()
        .map(|p| p as Arc<dyn steward_core::plug::Approver>);
    let service = Arc::new(Service::new(ports));
    passkeys.join(&service);
    let agent = Arc::new(Agent {
        host: Arc::clone(host),
        service,
        page,
        looking: Looking::default(),
        busy: AtomicUsize::new(0),
        last: Mutex::new(Instant::now()),
    });
    let _ = AGENT.set(Arc::clone(&agent));
    let sweeper = Arc::clone(&agent);
    thread::spawn(move || sweeper.sweep(&path));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let agent = Arc::clone(&agent);
            thread::spawn(move || agent.serve(stream));
        }
    });
    host.main_loop(screen_locked);
    drop(only);
    Ok(())
}

/// Ends the running agent, if there is one, and waits until it is gone. Without a message: `setup` is the unsigned copy,
/// which the agent does not answer, and after an update the agent's own file is another one, so nobody trusts it.
/// Whoever holds the lock file is the agent. `false`: one still runs.
pub fn end(dir: &Path) -> bool {
    let path = dir.join("agent.lock");
    let is_gone = || match File::open(&path) {
        Ok(f) => f.try_lock().is_ok(),
        // The file can be deleted under a running agent, which still answers then.
        Err(e) => {
            e.kind() == std::io::ErrorKind::NotFound
                && UnixStream::connect(socket_path(dir)).is_err()
        }
    };
    if is_gone() {
        return true;
    }
    let holders = Command::new("/usr/sbin/lsof")
        .args(["-t", "--"])
        .arg(&path)
        .output();
    for pid in String::from_utf8_lossy(&holders.map(|o| o.stdout).unwrap_or_default()).lines() {
        let _ = Command::new("/bin/kill").args(["-TERM", pid]).status();
    }
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(3) {
        if is_gone() {
            return true;
        }
        thread::sleep(Duration::from_millis(30));
    }
    false
}

/// Folders of commands whose `cwd` was never read.
fn forget_old_folders(dir: &Path) {
    let Ok(files) = fs::read_dir(dir.join("cwd")) else {
        return;
    };
    for f in files.flatten() {
        let is_old = f
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_hours(24)));
        if is_old {
            let _ = fs::remove_file(f.path());
        }
    }
}

fn quit(path: &Path) -> ! {
    let _ = fs::remove_file(path);
    std::process::exit(0)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts a connection as work for as long as it lives.
struct Busy<'a>(&'a Agent);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
        *lock(&self.0.last) = Instant::now();
    }
}

impl Agent {
    fn sweep(&self, path: &Path) {
        let mut looked = (SystemTime::now(), Instant::now());
        loop {
            thread::sleep(SWEEP);
            let now = (SystemTime::now(), Instant::now());
            let wall = now.0.duration_since(looked.0).unwrap_or_default();
            if slept(wall, now.1.duration_since(looked.1))
                && let Some(page) = &self.page
            {
                // The page stops with the Mac's sleep, and forgets its pairings (D156, D157).
                page.slept();
            }
            looked = now;
            let is_empty = self.service.sweep(|s| self.host.is_alive(s));
            // While the page runs it holds its port for the person's tabs: the agent stays (D157).
            let page_runs = self.page.as_ref().is_some_and(|p| p.port().is_some());
            if is_empty
                && self.busy.load(Ordering::SeqCst) == 0
                && !self.host.is_showing_secrets()
                && !page_runs
                && lock(&self.last).elapsed() > IDLE
            {
                quit(path);
            }
        }
    }

    fn serve(&self, stream: UnixStream) {
        // Checked before a single byte is read: nobody but this program gets an answer.
        let Some(peer) = self.host.peer(&stream) else {
            return;
        };
        self.busy.fetch_add(1, Ordering::SeqCst);
        let _busy = Busy(self);
        let Ok(mut line) = Line::new(stream) else {
            return;
        };
        let Ok(body) = line.receive::<Body>() else {
            return;
        };
        match body {
            Body::Run(run) => {
                let _ = match self.run(run, peer) {
                    Ok(allowed) => line
                        .send(&json!({ "ok": true }))
                        .and_then(|()| line.send(&allowed)),
                    Err(fail) => line.send(&wire::no(&fail)),
                };
            }
            Body::Call(call) => {
                let answer = self
                    .call(call, peer)
                    .map_or_else(|f| wire::no(&f), wire::yes);
                let _ = line.send(&answer);
            }
        }
    }

    fn run(&self, m: RunMessage, peer: Peer) -> Result<Allowed, Fail> {
        // What the caller claims about where it runs is checked here, with what the helper finds itself.
        let folder = workspace::within(&m.workspace.root, &m.folder);
        let ask = RunAsk {
            ticket: m.ticket,
            names: m.names,
            command: m.command,
            workspace: workspace::checked(m.workspace, &m.folder)?,
            folder,
            shell: steward_run::shell(Some(&m.shell)),
        };
        let run = self.service.run(
            &ask,
            peer.session,
            |secrets, allowed| {
                let host = self.host.as_ref();
                self.looking
                    .look(host, &self.service, &ask, secrets, peer.session, allowed)
            },
            |p| steward_run::resolve(p, &m.path, Path::new(&m.folder)),
        )?;
        let values = run
            .values
            .iter()
            .map(|(n, v)| (n.clone(), Zeroizing::new(B64.encode(v.expose()))))
            .collect();
        Ok(Allowed {
            command: run.command,
            program: run.plain.map(|p| p.program),
            values,
            note: self.looking.take_advice(peer.session).map(str::to_owned),
        })
    }

    /// Shows the window with the secrets as they are now. `why`: why the last change was not made.
    fn show(&self, opens: bool, why: Option<&str>) -> Result<(), Fail> {
        let (secrets, grants) = self.listed()?;
        let checkers = self.service.checkers_view(fingerprint)?;
        let host = self.host.as_ref();
        if host.show_secrets(&secrets, &grants, &checkers, why, opens, pressed) {
            Ok(())
        } else {
            Err(Fail::new(Code::Unavailable, "No window can be shown now."))
        }
    }

    fn listed(&self) -> Result<(Vec<View>, Vec<Grant>), Fail> {
        self.service.list(
            |p| !matches!(fs::metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        )
    }

    fn call(&self, call: Call, peer: Peer) -> Result<Value, Fail> {
        let s = &self.service;
        let secret = |view| json!({ "secret": view });
        let edited = |e: Edited| json!({ "secret": e.secret, "changed": e.changed });
        let checkers = || Ok::<_, Fail>(json!({ "checkers": s.checkers_view(fingerprint)? }));
        Ok(match call {
            Call::Status => local_status(self.host.as_ref()),
            Call::List => {
                let (secrets, grants) = self.listed()?;
                json!({ "protocol": PROTOCOL, "secrets": secrets, "grants": grants, "update": update::ready(self.host.as_ref(), VERSION) })
            }
            Call::Window => {
                self.show(true, None)?;
                json!({})
            }
            Call::Add {
                base,
                description,
                home,
                by,
                level,
                programs,
                rules,
            } => secret(s.add_asked(NewSecret {
                base,
                description,
                home,
                by,
                level,
                programs,
                rules: rules.into_iter().map(|r| (r.kind, r.text)).collect(),
            })?),
            Call::Edit {
                name,
                by,
                description,
                level,
                programs,
                new_value,
            } => edited(s.edit(
                &name,
                by,
                Edit {
                    description,
                    level,
                    programs,
                    new_value,
                },
            )?),
            Call::RuleAdd {
                name,
                by,
                kind,
                text,
            } => {
                let (view, id) = s.rule_add(&name, by, kind, &text)?;
                json!({ "secret": view, "id": id })
            }
            Call::RuleKind { name, by, id, kind } => edited(s.rule_kind(&name, by, id, kind)?),
            Call::RuleRemove { name, by, id } => secret(s.rule_remove(&name, by, id)?),
            Call::Allow {
                name,
                by,
                workspace,
                only,
            } => {
                let folder = workspace.root.clone();
                let workspace = workspace::checked(workspace, &folder)?;
                let (e, kind) = s.allow(&name, by, &workspace, only)?;
                json!({ "secret": e.secret, "changed": e.changed, "kind": kind })
            }
            Call::StopAllowing {
                name,
                by,
                workspace,
            } => {
                let folder = workspace.root.clone();
                let workspace = workspace::checked(workspace, &folder)?;
                let view = s.stop_allowing(&name, by, &workspace)?;
                json!({ "stopped": view.is_some() })
            }
            Call::Remove { name, by } => {
                s.remove(&name, by)?;
                json!({})
            }
            Call::RunOnce => {
                s.run_once(peer.session)?;
                json!({})
            }
            Call::Checkers => checkers()?,
            Call::JevKey => {
                s.set_jev_key()?;
                checkers()?
            }
            Call::CheckerAdd { name, path } => {
                s.add_checker(&name, &path)?;
                checkers()?
            }
            Call::CheckerTrust { name } => {
                let changed = s.trust_checker(&name, fingerprint)?;
                json!({ "checkers": s.checkers_view(fingerprint)?, "changed": changed })
            }
            Call::CheckerRemove { name } => {
                s.remove_checker(&name)?;
                checkers()?
            }
            Call::Log => json!({ "log": s.read_log(peer.session)? }),
            Call::LockAdd { name, lock } => edited(s.set_lock(&name, &lock, true)?),
            Call::LockRemove { name, lock } => edited(s.set_lock(&name, &lock, false)?),
            Call::Page { new } => {
                let page = self
                    .page
                    .as_ref()
                    .ok_or_else(|| Fail::invalid("This helper has no page."))?;
                if !new && page.watched() {
                    let settings = s.page_settings()?;
                    return Ok(
                        json!({ "watched": true, "place": settings.place, "passkeys": settings.passkeys.len() }),
                    );
                }
                let link = page.open().map_err(|e| {
                    Fail::new(
                        Code::Unavailable,
                        format!("The page could not start: {e:?}."),
                    )
                })?;
                let settings = s.page_settings()?;
                json!({ "url": link.url(), "place": settings.place, "passkeys": settings.passkeys.len() })
            }
            Call::Place { place } => {
                let changed = s.choose_place(place)?;
                json!({ "place": s.page_settings()?.place, "changed": changed })
            }
            Call::PagePasskeysRemove => {
                let removed = s.remove_page_passkeys()?;
                if let Some(page) = &self.page {
                    page.passkeys_changed();
                }
                json!({ "removed": removed })
            }
        })
    }
}

/// The answer of `status`, which needs no agent.
pub fn local_status(host: &dyn Host) -> Value {
    json!({ "ok": true, "version": VERSION, "protocol": PROTOCOL, "signed": host.is_signed(), "update": update::ready(host, VERSION) })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::slept;

    #[test]
    fn a_sleep_is_wall_time_the_mac_was_not_awake_for() {
        let s = Duration::from_secs;
        assert!(!slept(s(5), s(5)), "awake all along");
        assert!(!slept(s(40), s(40)), "a long sweep, awake");
        assert!(!slept(s(30), s(5)), "a small clock change");
        assert!(slept(s(3_605), s(5)), "an hour asleep");
        assert!(!slept(s(0), s(5)), "a clock set back is no sleep");
    }
}
