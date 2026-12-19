//! The background program of one user. It alone reads the store, shows windows and holds open values.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::BufReader,
    os::unix::{
        fs::{DirBuilderExt as _, PermissionsExt as _},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use steward_core::{
    Code, Fail, Secret,
    model::{Meta, Rule},
    service::{Edit, RunAsk, Service},
};
use zeroize::Zeroizing;

use crate::{
    host::{Host, Peer},
    update,
    wire::{self, Allowed, Body, Call, Message, PROTOCOL, RunMessage},
    workspace,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// With nothing open and nobody calling, the agent ends after this long.
const IDLE: Duration = Duration::from_mins(10);
const SWEEP: Duration = Duration::from_secs(5);
/// A Rex terminal that does not show up in this time is replaced by a window.
const TERMINAL_WAIT: Duration = Duration::from_secs(10);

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

/// A value somebody is typing in a terminal.
#[derive(Debug)]
struct Typing {
    /// The command that asked for the value. It may not type it itself.
    requester: u32,
    title: String,
    subtitle: String,
    started: mpsc::Sender<()>,
    done: mpsc::Sender<Result<Secret, Fail>>,
}

#[derive(Debug)]
struct Agent {
    host: Arc<dyn Host>,
    service: Arc<Service>,
    typing: Mutex<HashMap<String, Typing>>,
    busy: AtomicUsize,
    last: Mutex<Instant>,
}

static SERVICE: OnceLock<Arc<Service>> = OnceLock::new();

extern "C" fn screen_locked() {
    if let Some(s) = SERVICE.get() {
        s.lock_all();
    }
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
    let service = Arc::new(Service::new(host.ports()));
    let _ = SERVICE.set(Arc::clone(&service));
    let agent = Arc::new(Agent {
        host: Arc::clone(host),
        service,
        typing: Mutex::default(),
        busy: AtomicUsize::new(0),
        last: Mutex::new(Instant::now()),
    });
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
        loop {
            thread::sleep(SWEEP);
            let is_empty = self.service.sweep(|s| self.host.is_alive(s));
            if is_empty
                && self.busy.load(Ordering::SeqCst) == 0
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
        let Ok(mut out) = stream.try_clone() else {
            return;
        };
        let mut from = BufReader::new(stream);
        let Ok(message) = wire::receive::<Message>(&mut from) else {
            return;
        };
        if message.version != VERSION {
            let _ = wire::send(&mut out, &json!({ "restart": true }));
            quit(&socket_path(&self.host.data_dir()));
        }
        match message.body {
            Body::Typing(ticket) => self.typed(&ticket, peer, &mut from, &mut out),
            Body::Run(run) => {
                let _ = match self.run(run, peer) {
                    Ok(allowed) => wire::send(&mut out, &json!({ "ok": true }))
                        .and_then(|()| wire::send(&mut out, &allowed)),
                    Err(fail) => wire::send(&mut out, &wire::no(&fail)),
                };
            }
            Body::Call { call, rex } => {
                let mut terminal = rex.then_some((&mut from, &mut out));
                let answer = self
                    .call(call, peer, &mut terminal)
                    .map_or_else(|f| wire::no(&f), wire::yes);
                let _ = wire::send(&mut out, &answer);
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
        let run = self.service.run(&ask, peer.session, |p| {
            steward_run::resolve(p, &m.path, Path::new(&m.folder))
        })?;
        let values = run
            .values
            .iter()
            .map(|(n, v)| (n.clone(), Zeroizing::new(B64.encode(v.expose()))))
            .collect();
        Ok(Allowed {
            command: run.command,
            program: run.plain.map(|p| p.program),
            values,
        })
    }

    fn call(
        &self,
        call: Call,
        peer: Peer,
        terminal: &mut Option<(&mut BufReader<UnixStream>, &mut UnixStream)>,
    ) -> Result<Value, Fail> {
        let (s, session) = (&self.service, peer.session);
        let secret = |view| json!({ "secret": view });
        Ok(match call {
            Call::Status => local_status(self.host.as_ref()),
            Call::List => {
                let (secrets, grants) = s.list(|p| !matches!(fs::metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound))?;
                json!({ "secrets": secrets, "grants": grants, "update": update::ready(self.host.as_ref(), VERSION) })
            }
            Call::Add {
                name,
                base,
                description,
                home,
                by,
                level,
                programs,
                rules,
                timeout_sec,
            } => {
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                let rules = rules
                    .into_iter()
                    .zip(1..)
                    .map(|(r, id)| Rule {
                        id,
                        kind: r.kind,
                        text: r.text,
                        by,
                        at,
                    })
                    .collect();
                let meta = Meta {
                    name,
                    base,
                    description,
                    home,
                    created_at: at,
                    by,
                    described_by: by,
                    level,
                    rules,
                    programs,
                };
                s.check_new(&meta)?;
                let value = self.ask_value(
                    &meta.name,
                    &meta.description,
                    "Type the value of",
                    timeout_sec,
                    peer.pid,
                    terminal,
                )?;
                secret(s.add(meta, &value)?)
            }
            Call::SetValue {
                name,
                by: _,
                timeout_sec,
            } => {
                let (views, _) = s.list(|_| true)?;
                let v = views
                    .into_iter()
                    .find(|v| v.meta.name == name)
                    .ok_or_else(|| Fail::unknown(&name))?;
                // A protected secret asks for a touch first; the value is typed only after it.
                secret(s.set_value(&name, session, || {
                    self.ask_value(
                        &name,
                        &v.meta.description,
                        "Type the new value of",
                        timeout_sec,
                        peer.pid,
                        terminal,
                    )
                })?)
            }
            Call::Edit {
                name,
                by,
                description,
                level,
                programs,
            } => secret(s.edit(
                &name,
                by,
                Edit {
                    description,
                    level,
                    programs,
                },
                session,
            )?),
            Call::RuleAdd {
                name,
                by,
                kind,
                text,
            } => {
                let (view, id) = s.rule_add(&name, by, kind, &text, session)?;
                json!({ "secret": view, "id": id })
            }
            Call::RuleKind { name, by, id, kind } => {
                secret(s.rule_kind(&name, by, id, kind, session)?)
            }
            Call::RuleRemove { name, by, id } => secret(s.rule_remove(&name, by, id, session)?),
            Call::Grant {
                name,
                by,
                key,
                kind,
            } => secret(s.grant(&name, &key, kind, by, session)?),
            Call::Revoke { name, workspace } => secret(s.revoke(&name, &workspace)?),
            Call::Remove { name } => {
                s.remove(&name, session)?;
                json!({})
            }
            Call::Warn { ticket, warnings } => {
                s.warn(&ticket, warnings)?;
                json!({})
            }
            Call::Mask { names, text } => {
                let masked = s.mask(&names, &text, session)?;
                json!({ "complete": masked.is_some(), "text": masked.unwrap_or_default() })
            }
            Call::LockAdd { name, lock } => secret(s.set_lock(&name, &lock, true, session)?),
            Call::LockRemove { name, lock } => secret(s.set_lock(&name, &lock, false, session)?),
        })
    }

    /// Gets a value from the person: in a window, or in a Rex terminal when the caller offers one (D40, off since D66).
    fn ask_value(
        &self,
        name: &str,
        description: &str,
        title: &str,
        seconds: u32,
        requester: u32,
        terminal: &mut Option<(&mut BufReader<UnixStream>, &mut UnixStream)>,
    ) -> Result<Secret, Fail> {
        let seconds = seconds.clamp(10, 1800);
        let title = format!("{title} {name}");
        if let Some((from, out)) = terminal {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes)
                .map_err(|_| Fail::internal("No random bytes are available."))?;
            let ticket: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            let (started, has_started) = mpsc::channel();
            let (done, result) = mpsc::channel();
            lock(&self.typing).insert(
                ticket.clone(),
                Typing {
                    requester,
                    title: title.clone(),
                    subtitle: description.to_owned(),
                    started,
                    done,
                },
            );
            // The caller opens the terminal, which then connects with the ticket.
            let opened = wire::send(out, &json!({ "terminal": ticket })).is_ok()
                && wire::receive::<Value>(from).is_ok_and(|v| v["opened"] == true);
            if opened && has_started.recv_timeout(TERMINAL_WAIT).is_ok() {
                let got = result.recv_timeout(Duration::from_secs(seconds.into()));
                lock(&self.typing).remove(&ticket);
                return got.unwrap_or_else(|_| {
                    Err(Fail::new(Code::Timeout, "Nobody typed a value in time."))
                });
            }
            lock(&self.typing).remove(&ticket);
        }
        self.host.type_value(&title, description, seconds)
    }

    /// The terminal's side of `ask_value`. A terminal that closes early is a cancel.
    fn typed(
        &self,
        ticket: &str,
        peer: Peer,
        from: &mut BufReader<UnixStream>,
        out: &mut UnixStream,
    ) {
        let t = {
            let mut waiting = lock(&self.typing);
            // Looked at before it is taken: a refused caller cannot use up the ticket.
            if !waiting
                .get(ticket)
                .is_some_and(|t| may_type(peer, t.requester))
            {
                drop(waiting);
                let _ = wire::send(out, &wire::no(&Fail::invalid("This prompt is over.")));
                return;
            }
            waiting.remove(ticket)
        };
        let Some(t) = t else { return };
        let _ = t.started.send(());
        let cancelled = || Fail::new(Code::Declined, "The person cancelled.");
        let value = wire::send(
            out,
            &json!({ "ok": true, "title": t.title, "subtitle": t.subtitle }),
        )
        .and_then(|()| wire::receive::<Zeroizing<String>>(from))
        .ok()
        .and_then(|v| B64.decode(v.as_bytes()).ok())
        .filter(|v| !v.is_empty())
        .map(Secret::new);
        let _ = wire::send(out, &json!({ "ok": value.is_some() }));
        let _ = t.done.send(value.ok_or_else(cancelled));
    }
}

/// Whether a connection may type the value that `requester` asked for. The person's terminal is started by the
/// terminal program, so it is outside every Claude session. The command that asked, and anything Claude started, are
/// not: they could type the value themselves, with no person there.
fn may_type(peer: Peer, requester: u32) -> bool {
    peer.session.is_none() && peer.pid != requester
}

/// The answer of `status`, which needs no agent.
pub fn local_status(host: &dyn Host) -> Value {
    json!({ "ok": true, "version": VERSION, "protocol": PROTOCOL, "signed": host.is_signed(), "update": update::ready(host, VERSION) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use steward_core::model::Session;

    fn peer(pid: u32, session: Option<Session>) -> Peer {
        Peer { pid, session }
    }

    #[test]
    fn only_a_terminal_that_is_neither_the_asker_nor_claudes_may_type() {
        let claude = Some(Session { pid: 9, started: 1 });
        assert!(may_type(peer(200, None), 100), "a terminal of its own");
        assert!(!may_type(peer(100, None), 100), "the command that asked");
        assert!(
            !may_type(peer(200, claude), 100),
            "something Claude started"
        );
        assert!(!may_type(peer(100, claude), 100));
    }
}
