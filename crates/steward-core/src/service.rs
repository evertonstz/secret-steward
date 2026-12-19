//! The helper's decisions, from the stored secrets to what may run.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::{
    Code, Fail, Secret,
    approval::{Approval, Desk},
    mask::Masker,
    model::{
        Data, Entry, Grant, GrantKind, Level, Meta, Rule, RuleKind, Session, View, Who, Workspace,
    },
    open::OpenValues,
    plain::{self, PlainCall},
    plug::{Approver, Clock, Lock, Random, Store},
    policy,
    request::{Action, Ask, Request},
    seal,
    sheet::CLAUDE,
};

const CHECK_SECONDS: u64 = 15 * 60;
const CHECKS_MAX: usize = 500;
/// At most this many warnings are shown, and this many characters in all: the window must stay readable, and the
/// Touch ID control must stay in view.
const WARNINGS_MAX: usize = 5;
const WARNINGS_CHARS: usize = 2000;
const WARNING_MAX: usize = 600;
pub const NO_CHECKS: &str = "The AI checks did not run for this command.";
/// In front of every warning that a caller sent: the helper cannot tell whether it is true, and says so.
pub const FROM_PLUGIN: &str = "From the plugin, not checked by the helper: ";
pub const LEFT_OUT: &str = "More warnings from the plugin were left out.";

#[derive(Debug, Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub random: Arc<dyn Random>,
    pub store: Arc<dyn Store>,
    pub approver: Arc<dyn Approver>,
    /// The first one protects new secrets.
    pub locks: Vec<Arc<dyn Lock>>,
}

#[derive(Debug, Default)]
struct State {
    data: Option<Data>,
    open: OpenValues,
    desk: Desk,
    /// What the plugin's checks found, by ticket, until the command runs.
    checks: HashMap<String, Check>,
}

#[derive(Debug)]
struct Check {
    warnings: Vec<String>,
    at: u64,
    /// Something did not fit the caps.
    left_out: bool,
}

impl Check {
    /// What the window shows: at most `WARNINGS_MAX` lines, each marked as the plugin's.
    fn shown(&self) -> Vec<String> {
        let keep = if self.left_out {
            WARNINGS_MAX - 1
        } else {
            WARNINGS_MAX
        };
        let mut out: Vec<String> = self
            .warnings
            .iter()
            .take(keep)
            .map(|w| format!("{FROM_PLUGIN}{w}"))
            .collect();
        if self.left_out {
            out.push(LEFT_OUT.to_owned());
        }
        out
    }
}

#[derive(Debug)]
pub struct Service {
    ports: Ports,
    state: Mutex<State>,
    /// One question at a time: the minute of a request starts when its window can show.
    asking: Mutex<()>,
}

#[derive(Debug, Clone)]
pub struct RunAsk {
    pub ticket: String,
    pub names: Vec<String>,
    pub command: String,
    pub workspace: Workspace,
    pub folder: String,
    /// The shell that runs a command which is not a plain call.
    pub shell: String,
}

/// What may run now, once.
#[derive(Debug)]
pub struct Run {
    /// Taken from the approved text when anybody was asked.
    pub command: String,
    /// Set when a program list applies: run this and no shell. The program is the resolved path.
    pub plain: Option<PlainCall>,
    pub values: Vec<(String, Arc<Secret>)>,
}

#[derive(Debug, Default, Clone)]
pub struct Edit {
    pub description: Option<String>,
    pub level: Option<Level>,
    pub programs: Option<Vec<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere must not stop the helper from locking or refusing.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn name_of(session: Option<Session>) -> String {
    session.map_or_else(
        || "a program outside Claude Code".to_owned(),
        |s| format!("{CLAUDE}{}", s.pid),
    )
}

impl Service {
    pub fn new(ports: Ports) -> Self {
        Self {
            ports,
            state: Mutex::default(),
            asking: Mutex::default(),
        }
    }

    /// The turn to ask the person something. A window for a value takes it too: two at once would hide one another.
    pub fn turn(&self) -> MutexGuard<'_, ()> {
        lock(&self.asking)
    }

    fn now(&self) -> u64 {
        self.ports.clock.now()
    }

    fn locks(&self) -> Vec<&dyn Lock> {
        self.ports.locks.iter().map(AsRef::as_ref).collect()
    }

    /// The locks of one secret, by id.
    fn locks_named(&self, ids: &[String]) -> Result<Vec<&dyn Lock>, Fail> {
        ids.iter()
            .map(|id| {
                self.locks()
                    .into_iter()
                    .find(|l| l.id() == id)
                    .ok_or_else(|| Fail::invalid(format!("There is no lock named {id}.")))
            })
            .collect()
    }

    fn data(&self) -> Result<Data, Fail> {
        let mut state = lock(&self.state);
        self.loaded(&mut state).cloned()
    }

    fn loaded<'a>(&self, state: &'a mut State) -> Result<&'a Data, Fail> {
        let data =
            match state.data.take() {
                Some(data) => data,
                None => self.ports.store.load().map_err(|e| {
                    Fail::internal(format!("The secret store could not be read: {e}."))
                })?,
            };
        Ok(state.data.insert(data))
    }

    /// Changes the store. Nothing changes in memory unless the write succeeded.
    fn change<T>(&self, change: impl FnOnce(&mut Data) -> Result<T, Fail>) -> Result<T, Fail> {
        let mut state = lock(&self.state);
        let mut data = self.loaded(&mut state)?.clone();
        let out = change(&mut data)?;
        self.ports
            .store
            .save(&data)
            .map_err(|e| Fail::internal(format!("The secret store could not be written: {e}.")))?;
        state.data = Some(data);
        Ok(out)
    }

    fn entry(&self, name: &str) -> Result<Entry, Fail> {
        self.data()?.entry(name).cloned()
    }

    /// Asks the person about one request. The caller holds `asking`.
    fn ask(&self, ask: Ask) -> Result<(Request, Approval), Fail> {
        let mut nonce = [0; 16];
        self.ports
            .random
            .fill(&mut nonce)
            .map_err(|_| Fail::internal("No random bytes are available."))?;
        let request = lock(&self.state).desk.issue(ask, nonce, self.now());
        let answer = self.ports.approver.ask(&request);
        let now = self.now();
        let approval = lock(&self.state).desk.check(&request, answer, now)?;
        Ok((request, approval))
    }

    // ---- reading ----

    /// `exists`: whether a granted folder is still there. Grants of vanished folders go (D13).
    pub fn list(&self, exists: impl Fn(&str) -> bool) -> Result<(Vec<View>, Vec<Grant>), Fail> {
        let mut data = self.data()?;
        if data.grants.iter().any(|g| !exists(&g.key)) {
            data = self.change(|d| {
                d.grants.retain(|g| exists(&g.key));
                Ok(d.clone())
            })?;
        }
        Ok((data.secrets.iter().map(Entry::view).collect(), data.grants))
    }

    /// Masks values in a text. `None` when a named secret is locked now.
    pub fn mask(
        &self,
        names: &[String],
        text: &str,
        session: Option<Session>,
    ) -> Result<Option<String>, Fail> {
        let mut values = Vec::new();
        for name in names {
            let entry = self.entry(name)?;
            let value = match entry.meta.level {
                Level::Open => Some(Arc::new(seal::open_unprotected(name, &entry.sealed)?)),
                Level::Session => {
                    session.and_then(|s| lock(&self.state).open.take_out(s, name, self.now()))
                }
                Level::Always => None,
            };
            let Some(value) = value else { return Ok(None) };
            values.push((name.clone(), value));
        }
        let masked = Masker::new(values.iter().map(|(n, v)| (n.as_str(), v.as_ref())))
            .whole(text.as_bytes());
        Ok(Some(String::from_utf8_lossy(&masked).into_owned()))
    }

    // ---- running ----

    /// The plugin's checks are done for this ticket. They can only add warnings (D39).
    pub fn warn(&self, ticket: &str, warnings: Vec<String>) -> Result<(), Fail> {
        check_ticket(ticket)?;
        let now = self.now();
        let mut state = lock(&self.state);
        state.checks.retain(|_, c| c.at + CHECK_SECONDS > now);
        if state.checks.len() >= CHECKS_MAX {
            return Err(Fail::internal("Too many commands are waiting."));
        }
        let check = state
            .checks
            .entry(ticket.to_owned())
            .or_insert_with(|| Check {
                warnings: Vec::new(),
                at: now,
                left_out: false,
            });
        // Added to, never replaced: a later message cannot take a warning away.
        let mut chars: usize = check.warnings.iter().map(|w| w.chars().count()).sum();
        for w in warnings {
            let w: String = w.trim().chars().take(WARNING_MAX).collect();
            if w.is_empty() {
                continue;
            }
            let n = w.chars().count();
            if check.warnings.len() >= WARNINGS_MAX || chars + n > WARNINGS_CHARS {
                check.left_out = true;
            } else {
                chars += n;
                check.warnings.push(w);
            }
        }
        Ok(())
    }

    /// Decides whether a command may run, asks the person where a secret needs it, and opens the secrets.
    /// `resolve` finds a program on the caller's PATH.
    pub fn run(
        &self,
        ask: &RunAsk,
        session: Option<Session>,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> Result<Run, Fail> {
        check_ticket(&ask.ticket)?;
        if ask.names.is_empty() || ask.names.len() > 16 {
            return Err(Fail::invalid("The command names no secret."));
        }
        // The workspace is the caller's claim; the folder is where the command really is. A command cannot borrow the
        // scope of a workspace it is not in.
        if !policy::covers(&ask.workspace.root, &ask.folder) {
            return Err(Fail::invalid(format!(
                "The command's folder {} is not inside the workspace {}.",
                ask.folder, ask.workspace.root
            )));
        }
        let data = self.data()?;
        let mut entries: Vec<Entry> = Vec::new();
        for name in &ask.names {
            let entry = data.entry(name)?;
            if !policy::is_usable(&entry.meta, &data.grants, &ask.workspace) {
                return Err(Fail::new(
                    Code::NotUsable,
                    format!("{name} is not usable in {}.", ask.workspace.root),
                ));
            }
            if !entries.iter().any(|e| e.meta.name == *name) {
                entries.push(entry.clone());
            }
        }
        let plain = plain_call(&entries, ask, resolve)?;
        let program = plain
            .as_ref()
            .map_or(ask.shell.as_str(), |p| p.program.as_str())
            .to_owned();
        let found = lock(&self.state).checks.remove(&ask.ticket);
        let warnings = found.map_or_else(|| vec![NO_CHECKS.to_owned()], |c| c.shown());

        let mut values = Vec::new();
        let mut command = ask.command.clone();
        for entry in &entries {
            let name = &entry.meta.name;
            if entry.meta.level == Level::Open {
                let value = seal::open_unprotected(name, &entry.sealed)?;
                values.push((name.clone(), Arc::new(value)));
                continue;
            }
            // The session that may keep it open.
            let keeper = session.filter(|_| entry.meta.level == Level::Session);
            let opened =
                || keeper.and_then(|s| lock(&self.state).open.take_out(s, name, self.now()));
            if let Some(value) = opened() {
                values.push((name.clone(), value));
                continue;
            }
            let _one = self.turn();
            // Another command may have opened it while this one waited for its turn.
            if let Some(value) = opened() {
                values.push((name.clone(), value));
                continue;
            }
            let (request, approval) = self.ask(Ask {
                action: Action::Run,
                secret: name.clone(),
                level: entry.meta.level,
                program: program.clone(),
                folder: ask.folder.clone(),
                asked_by: name_of(session),
                warnings: warnings.clone(),
                body: ask.command.clone(),
            })?;
            // What runs is what the approved text says.
            command = Request::parse(request.text())?.ask().body.clone();
            let locks = self.locks();
            let value = Arc::new(seal::open_locked(name, &entry.sealed, &locks, approval)?);
            if let Some(s) = keeper {
                let now = self.now();
                lock(&self.state).open.put(s, name, Arc::clone(&value), now);
            }
            values.push((name.clone(), value));
        }
        if command != ask.command {
            return Err(Fail::internal(
                "The approved command is not the one that was asked for.",
            ));
        }
        Ok(Run {
            command,
            plain,
            values,
        })
    }

    // ---- changing ----

    /// Checks a new secret before anybody types its value.
    pub fn check_new(&self, meta: &Meta) -> Result<(), Fail> {
        policy::check(meta, None)?;
        if self.data()?.find(&meta.name).is_some() {
            return Err(Fail::invalid(format!(
                "A secret named {} already exists.",
                meta.name
            )));
        }
        Ok(())
    }

    pub fn add(&self, mut meta: Meta, value: &Secret) -> Result<View, Fail> {
        // One clock, and the helper's own numbers: what the caller says about either does not count.
        meta.created_at = self.now();
        for (rule, id) in meta.rules.iter_mut().zip(1..) {
            (rule.id, rule.at) = (id, meta.created_at);
        }
        self.check_new(&meta)?;
        policy::check_value(value.expose())?;
        let locks = self.locks();
        let sealed = seal::seal(
            &meta.name,
            value,
            meta.level,
            locks.get(..1).unwrap_or_default(),
            self.ports.random.as_ref(),
        )?;
        let entry = Entry { meta, sealed };
        self.change(|d| {
            if d.find(&entry.meta.name).is_some() {
                return Err(Fail::invalid("A secret with that name already exists."));
            }
            d.secrets.push(entry.clone());
            Ok(entry.view())
        })
    }

    /// Replaces the value. For a protected secret the person touches first, and only then is `typed` called to get the
    /// new value: nobody types for a request that was refused.
    pub fn set_value(
        &self,
        name: &str,
        session: Option<Session>,
        typed: impl FnOnce() -> Result<Secret, Fail>,
    ) -> Result<View, Fail> {
        let entry = self.entry(name)?;
        if entry.meta.level != Level::Open {
            self.confirm_change(
                &entry,
                "The stored value is replaced with a new one.".to_owned(),
                session,
            )?;
        }
        let value = typed()?;
        policy::check_value(value.expose())?;
        let sealed = self.reseal(&entry, &value, entry.meta.level, &entry.locks())?;
        let view = self.replace(
            &entry,
            Entry {
                meta: entry.meta.clone(),
                sealed,
            },
        )?;
        lock(&self.state).open.lock_secret(name);
        Ok(view)
    }

    fn reseal(
        &self,
        entry: &Entry,
        value: &Secret,
        level: Level,
        locks: &[String],
    ) -> Result<crate::model::SealedValue, Fail> {
        seal::seal(
            &entry.meta.name,
            value,
            level,
            &self.locks_named(locks)?,
            self.ports.random.as_ref(),
        )
    }

    /// Writes `new` over `old`, unless the secret changed in between (a window was open).
    fn replace(&self, old: &Entry, new: Entry) -> Result<View, Fail> {
        self.change(|d| {
            let slot = d
                .secrets
                .iter_mut()
                .find(|s| s.meta.name == old.meta.name)
                .ok_or_else(|| Fail::unknown(&old.meta.name))?;
            if slot != old {
                return Err(Fail::internal("The secret changed meanwhile. Try again."));
            }
            *slot = new;
            Ok(slot.view())
        })
    }

    /// Asks for a touch for a change, whatever the secret's level: one that needs no touch to run still needs one to
    /// lose a rule or a program limit.
    fn ask_change(
        &self,
        entry: &Entry,
        change: String,
        session: Option<Session>,
    ) -> Result<Approval, Fail> {
        let _one = self.turn();
        let (_, approval) = self.ask(Ask {
            action: Action::Change,
            secret: entry.meta.name.clone(),
            level: entry.meta.level,
            program: String::new(),
            folder: String::new(),
            asked_by: name_of(session),
            warnings: Vec::new(),
            body: change,
        })?;
        Ok(approval)
    }

    /// [`Self::ask_change`] for a change that opens no value: the lock still has to open for the yes.
    fn confirm_change(
        &self,
        entry: &Entry,
        change: String,
        session: Option<Session>,
    ) -> Result<(), Fail> {
        let approval = self.ask_change(entry, change, session)?;
        self.prove(entry, approval)
    }

    fn prove(&self, entry: &Entry, approval: Approval) -> Result<(), Fail> {
        seal::prove(
            &entry.meta.name,
            &entry.locks(),
            &self.locks(),
            self.ports.random.as_ref(),
            approval,
        )
    }

    fn change_meta(
        &self,
        name: &str,
        by: Who,
        session: Option<Session>,
        edit: impl FnOnce(&mut Meta) -> Result<(), Fail>,
    ) -> Result<View, Fail> {
        let old = self.entry(name)?;
        let mut meta = old.meta.clone();
        edit(&mut meta)?;
        policy::check(&meta, Some(&old.meta))?;
        let changes = policy::loosened(&old.meta, &meta);
        if by == Who::Agent && !changes.is_empty() {
            return Err(Fail::new(
                Code::NotAllowed,
                "Only the person can loosen a secret, with the /secret command.",
            ));
        }
        let approval = if changes.is_empty() {
            None
        } else {
            Some(self.ask_change(&old, changes.join("\n"), session)?)
        };
        let sealed = match (old.meta.level, meta.level, approval) {
            (Level::Session | Level::Always, Level::Open, Some(approval)) => {
                let value = seal::open_locked(name, &old.sealed, &self.locks(), approval)?;
                self.reseal(&old, &value, meta.level, &old.locks())?
            }
            (Level::Session | Level::Always, Level::Open, None) => {
                return Err(Fail::internal("This change needs an approval."));
            }
            (was, will, approval) => {
                if let Some(approval) = approval {
                    self.prove(&old, approval)?;
                }
                if was == Level::Open && will != Level::Open {
                    let value = seal::open_unprotected(name, &old.sealed)?;
                    self.reseal(&old, &value, will, &old.locks())?
                } else {
                    old.sealed.clone()
                }
            }
        };
        let is_new_level = old.meta.level != meta.level;
        let view = self.replace(&old, Entry { meta, sealed })?;
        if is_new_level {
            lock(&self.state).open.lock_secret(name);
        }
        Ok(view)
    }

    pub fn edit(
        &self,
        name: &str,
        by: Who,
        edit: Edit,
        session: Option<Session>,
    ) -> Result<View, Fail> {
        self.change_meta(name, by, session, |m| {
            if let Some(d) = edit.description {
                m.description = d;
                m.described_by = by;
            }
            if let Some(l) = edit.level {
                m.level = l;
            }
            if let Some(p) = edit.programs {
                m.programs = p;
            }
            Ok(())
        })
    }

    pub fn rule_add(
        &self,
        name: &str,
        by: Who,
        kind: RuleKind,
        text: &str,
        session: Option<Session>,
    ) -> Result<(View, u32), Fail> {
        let at = self.now();
        let mut id = 0;
        let view = self.change_meta(name, by, session, |m| {
            id = m.rules.iter().map(|r| r.id).max().unwrap_or(0) + 1;
            m.rules.push(Rule {
                id,
                kind,
                text: text.trim().to_owned(),
                by,
                at,
            });
            Ok(())
        })?;
        Ok((view, id))
    }

    pub fn rule_kind(
        &self,
        name: &str,
        by: Who,
        id: u32,
        kind: RuleKind,
        session: Option<Session>,
    ) -> Result<View, Fail> {
        self.change_meta(name, by, session, |m| {
            let rule = m
                .rules
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| Fail::invalid(format!("{name} has no rule {id}.")))?;
            rule.kind = kind;
            Ok(())
        })
    }

    pub fn rule_remove(
        &self,
        name: &str,
        by: Who,
        id: u32,
        session: Option<Session>,
    ) -> Result<View, Fail> {
        self.change_meta(name, by, session, |m| {
            let before = m.rules.len();
            m.rules.retain(|r| r.id != id);
            if m.rules.len() == before {
                Err(Fail::invalid(format!("{name} has no rule {id}.")))
            } else {
                Ok(())
            }
        })
    }

    pub fn grant(
        &self,
        name: &str,
        key: &str,
        kind: GrantKind,
        by: Who,
        session: Option<Session>,
    ) -> Result<View, Fail> {
        if by == Who::Agent {
            return Err(Fail::new(
                Code::NotAllowed,
                "Only the person can give a secret more access, with the /secret command.",
            ));
        }
        policy::check_folder(key)?;
        let entry = self.entry(name)?;
        let place = match kind {
            GrantKind::Path => format!("It becomes usable in {key}."),
            GrantKind::Repo => format!("It becomes usable in every worktree of {key}."),
        };
        // A touch, whoever asks: a grant gives more access.
        self.confirm_change(&entry, place, session)?;
        let at = self.now();
        self.change(|d| {
            let view = d.entry(name)?.view();
            d.grants
                .retain(|g| !(g.name == name && g.key == key && g.kind == kind));
            d.grants.push(Grant {
                name: name.to_owned(),
                key: key.to_owned(),
                kind,
                at,
            });
            Ok(view)
        })
    }

    pub fn revoke(&self, name: &str, ws: &Workspace) -> Result<View, Fail> {
        self.change(|d| {
            let view = d.entry(name)?.view();
            d.grants
                .retain(|g| !(g.name == name && policy::reaches(g, ws)));
            Ok(view)
        })
    }

    pub fn remove(&self, name: &str, session: Option<Session>) -> Result<(), Fail> {
        let entry = self.entry(name)?;
        self.confirm_change(
            &entry,
            "The secret and its stored value are deleted.".to_owned(),
            session,
        )?;
        self.change(|d| {
            let before = d.secrets.len();
            d.secrets.retain(|s| s.meta.name != name);
            d.grants.retain(|g| g.name != name);
            if d.secrets.len() == before {
                Err(Fail::unknown(name))
            } else {
                Ok(())
            }
        })?;
        lock(&self.state).open.lock_secret(name);
        Ok(())
    }

    /// Adds or removes a lock of one secret (D52). Both take a touch, whatever the level, and give the value a new key.
    pub fn set_lock(
        &self,
        name: &str,
        id: &str,
        on: bool,
        session: Option<Session>,
    ) -> Result<View, Fail> {
        let old = self.entry(name)?;
        let mut now = old.locks();
        let has = now.iter().any(|l| l == id);
        if has == on {
            return Ok(old.view());
        }
        if on {
            now.push(id.to_owned());
        } else {
            now.retain(|l| l != id);
        }
        self.locks_named(&now)?;
        if now.is_empty() {
            return Err(Fail::invalid("A secret keeps at least one lock."));
        }
        let what = if on {
            format!("A second lock is added: {id}. Either one opens the secret.")
        } else {
            format!("The {id} lock is removed.")
        };
        let approval = self.ask_change(&old, what, session)?;
        let value = if old.meta.level == Level::Open {
            self.prove(&old, approval)?;
            seal::open_unprotected(name, &old.sealed)?
        } else {
            seal::open_locked(name, &old.sealed, &self.locks(), approval)?
        };
        let sealed = self.reseal(&old, &value, old.meta.level, &now)?;
        self.replace(
            &old,
            Entry {
                meta: old.meta.clone(),
                sealed,
            },
        )
    }

    // ---- locking again (D41) ----

    pub fn lock_all(&self) {
        lock(&self.state).open.lock_all();
    }

    /// Drops what is too old or belongs to a session that ended. True when nothing is open any more.
    pub fn sweep(&self, is_alive: impl Fn(Session) -> bool) -> bool {
        let now = self.now();
        let mut state = lock(&self.state);
        state.open.expire(now);
        state.open.keep_sessions(is_alive);
        state.open.is_empty()
    }
}

/// Whether a text has the shape of a ticket: 32 lowercase hex characters.
pub fn is_ticket(ticket: &str) -> bool {
    ticket.len() == 32
        && ticket
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn check_ticket(ticket: &str) -> Result<(), Fail> {
    if is_ticket(ticket) {
        Ok(())
    } else {
        Err(Fail::invalid("The ticket is not valid."))
    }
}

/// With a program list on any of the secrets, the command must be a plain call that every list allows (D62).
fn plain_call(
    entries: &[Entry],
    ask: &RunAsk,
    resolve: impl Fn(&str) -> Option<String>,
) -> Result<Option<PlainCall>, Fail> {
    let limited: Vec<&Meta> = entries
        .iter()
        .map(|e| &e.meta)
        .filter(|m| !m.programs.is_empty())
        .collect();
    let Some(first) = limited.first() else {
        return Ok(None);
    };
    let refuse = |why: &str| {
        Fail::new(
            Code::ProgramRefused,
            format!(
                "{} may only be used in a plain {} command. The command {why}.",
                first.name,
                first.programs.join(" or ")
            ),
        )
    };
    let mut call = plain::parse(&ask.command, &ask.names).map_err(refuse)?;
    if let Some((name, _)) = call.env.iter().find(|(n, _)| plain::is_forbidden_env(n)) {
        return Err(Fail::new(
            Code::NotAllowed,
            format!(
                "{name} cannot be set in front of {}: it can make the program run other code.",
                call.program
            ),
        ));
    }
    for m in &limited {
        if !plain::is_listed(&call.program, &m.programs) {
            return Err(refuse(&format!("runs {}", call.program)));
        }
    }
    call.program = resolve(&call.program)
        .ok_or_else(|| refuse(&format!("runs {}, which was not found", call.program)))?;
    Ok(Some(call))
}
