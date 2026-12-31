//! The helper's decisions, from the stored secrets to what may run.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use crate::{
    Code, Fail, Secret,
    approval::{Approval, Consent, Desk, Given, SAID_NO},
    asks,
    check::{Looked, Refusal, Verdict, brief},
    log::{LogEntry, Outcome},
    model::{
        Checkers, Data, Entry, Grant, GrantKind, Key, Level, Meta, Rule, RuleKind, STORE_VERSION,
        STORE_VERSION_BEFORE_CHECKERS, STORE_VERSION_BEFORE_PAGE, Session, View, Who, Workspace,
    },
    open::OpenValues,
    plain::{self, PlainCall},
    plug::{Approver, Clock, Lock, LogFile, Random, Store},
    policy,
    question::{Filled, Finding, Needs, Question},
    request::Request,
    seal,
};

mod extras;
mod page;
pub use page::PAGE_PASSKEYS_MAX;

/// How a Claude Code session is named in a request.
const CLAUDE: &str = "Claude Code session ";
/// A command let through after a refusal may run for this long (D29).
pub(crate) const ALLOW_SECONDS: u64 = 10 * 60;
const NAME_TRIES: usize = 20;

#[derive(Debug, Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub random: Arc<dyn Random>,
    pub store: Arc<dyn Store>,
    pub log: Arc<dyn LogFile>,
    /// Where the person can be asked, the preferred one first (D81).
    pub places: Vec<Arc<dyn Approver>>,
    /// The localhost page, asked first when the person chose it (D148). None: this helper has no page.
    pub page: Option<Arc<dyn Approver>>,
    /// The first one protects new secrets.
    pub locks: Vec<Arc<dyn Lock>>,
}

#[derive(Debug, Default)]
struct State {
    data: Option<Data>,
    open: OpenValues,
    desk: Desk,
    /// The last refused command of each session, and how many were refused in a row.
    refused: HashMap<Option<Session>, Refused>,
    /// Commands the person let through once.
    allowed: Vec<Allowed>,
}

#[derive(Debug, Clone)]
struct Refused {
    command: String,
    secret: String,
    key: String,
    refusal: Refusal,
    is_unread: bool,
    streak: u32,
}

#[derive(Debug)]
struct Allowed {
    session: Option<Session>,
    command: String,
    key: String,
    /// What it broke, for the log.
    broke: String,
    until: u64,
}

/// How a run went, for the log.
#[derive(Debug)]
struct Course {
    /// How it may run: nobody asked, asked, or let through once.
    ran: Outcome,
    why: Vec<String>,
    /// Every value that was open on the way.
    seen: Vec<(String, Arc<Secret>)>,
}

impl Default for Course {
    fn default() -> Self {
        Self {
            ran: Outcome::Ran,
            why: Vec::new(),
            seen: Vec::new(),
        }
    }
}

/// A new secret as it was asked for. The helper gives it its name.
#[derive(Debug, Clone)]
pub struct NewSecret {
    pub base: String,
    pub description: String,
    pub home: String,
    pub by: Who,
    pub level: Option<Level>,
    pub programs: Vec<String>,
    pub rules: Vec<(RuleKind, String)>,
}

#[derive(Debug)]
pub struct Service {
    ports: Ports,
    state: Mutex<State>,
    /// One question at a time: the minute of a request starts when its window can show.
    asking: Mutex<()>,
    /// Questions that wait for their turn.
    waiting: AtomicUsize,
    /// The log is read and written whole.
    logging: Mutex<()>,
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
    /// The person types a new value in the same question.
    pub new_value: bool,
}

/// A secret after a change that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub secret: View,
    /// False when it was like that already: then nobody was asked.
    pub changed: bool,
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
            waiting: AtomicUsize::default(),
            logging: Mutex::default(),
        }
    }

    /// The turn to ask the person something: two windows at once would hide one another.
    fn turn(&self) -> MutexGuard<'_, ()> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let turn = lock(&self.asking);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        turn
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
        // An older version would drop what it does not know without a word. It refuses a higher number instead.
        data.version = if !data.page.is_unset() {
            STORE_VERSION
        } else if data.checkers != Checkers::default() {
            STORE_VERSION_BEFORE_PAGE
        } else {
            STORE_VERSION_BEFORE_CHECKERS
        };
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

    /// Asks the person, at the first place that can give the yes this question needs (D81). The caller holds `asking`.
    fn ask(&self, question: Question) -> Result<(Request, Given, Filled), Fail> {
        let needs = question.needs();
        let settings = self.data()?.page;
        // The page, when the person chose it, a passkey may pair its tabs and a paired tab watches it (D158). A value
        // is typed at this Mac only.
        let takes_a_value = question
            .parts
            .iter()
            .any(|p| matches!(p, crate::question::Part::Value { .. }));
        let page = self.ports.page.iter().filter(|_| {
            settings.place == crate::model::Place::Page
                && !settings.passkeys.is_empty()
                && !takes_a_value
        });
        let page = page.filter(|p| p.present());
        let place = page
            .chain(self.ports.places.iter())
            .find(|p| p.strongest() >= needs)
            .ok_or_else(|| {
                Fail::new(
                    Code::Unavailable,
                    "There is no place to ask the person for this.",
                )
            })?;
        let mut nonce = [0; 16];
        self.ports
            .random
            .fill(&mut nonce)
            .map_err(|_| Fail::internal("No random bytes are available."))?;
        let request = lock(&self.state).desk.issue(question, nonce, self.now())?;
        let answer = place.ask(&request, self.waiting.load(Ordering::SeqCst));
        let now = self.now();
        let (given, filled) = lock(&self.state).desk.check(&request, answer, now)?;
        Ok((request, given, filled))
    }

    /// A yes that a lock can open with. A question that needs less is a mistake here, and is refused.
    fn ask_touch(&self, question: Question) -> Result<(Request, Approval, Filled), Fail> {
        if question.needs() != Needs::Touch {
            return Err(Fail::internal("This question asks for too little."));
        }
        match self.ask(question)? {
            (request, Given::Lock(approval), filled) => Ok((request, approval, filled)),
            (_, Given::Click(_), _) => Err(Fail::new(
                Code::Declined,
                "This needs a touch, not a click.",
            )),
        }
    }

    /// A yes where a click is enough. One that came with a lock's proof, as another device sends it, counts once that
    /// lock has opened.
    fn ask_click(&self, question: Question) -> Result<(Consent, Filled), Fail> {
        if question.needs() != Needs::Click {
            return Err(Fail::internal("This question needs more than a click."));
        }
        let (_, given, filled) = self.ask(question)?;
        let consent = match given {
            Given::Click(consent) => consent,
            Given::Lock(approval) => {
                let name = approval.secret().to_owned();
                self.prove_with_any(&name, approval)?;
                Desk::consent_of_a_proven_yes()
            }
        };
        Ok((consent, filled))
    }

    /// Uses a yes up with any lock of this Mac, for what no secret's own locks guard.
    fn prove_with_any(&self, name: &str, approval: Approval) -> Result<(), Fail> {
        let locks = self.locks();
        let all: Vec<String> = locks.iter().map(|l| l.id().to_owned()).collect();
        seal::prove(name, &all, &locks, self.ports.random.as_ref(), approval)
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

    /// The value, when it opens without asking anybody.
    fn open_now(&self, name: &str, session: Option<Session>) -> Result<Option<Arc<Secret>>, Fail> {
        let entry = self.entry(name)?;
        Ok(match entry.meta.level {
            Level::Open => Some(Arc::new(seal::open_unprotected(name, &entry.sealed)?)),
            Level::Session => {
                session.and_then(|s| lock(&self.state).open.take_out(s, name, self.now()))
            }
            Level::Always => None,
        })
    }

    // ---- running ----

    /// Decides whether a command may run, asks the person where a secret or a finding needs it, and opens the secrets.
    ///
    /// `look` checks the command, whoever sent it. It gets the secrets, and a way to ask whether the person let exactly
    /// this command through (by its key). `resolve` finds a program on the caller's PATH.
    pub fn run(
        &self,
        ask: &RunAsk,
        session: Option<Session>,
        look: impl FnOnce(&[Meta], &dyn Fn(&str) -> bool) -> Looked,
        resolve: impl Fn(&str) -> Option<String>,
    ) -> Result<Run, Fail> {
        // Every value that is open now or gets opened on the way: the log hides them, however the run ends.
        let open = |n: &String| Some((n.clone(), self.open_now(n, session).ok()??));
        let mut course = Course {
            seen: ask.names.iter().filter_map(open).collect(),
            ..Course::default()
        };
        let run = self.decide_run(ask, session, look, resolve, &mut course);
        let Course { ran, mut why, seen } = course;
        let outcome = match &run {
            Ok(_) => ran,
            Err(f) if f.code == Code::Refused => Outcome::Refused,
            Err(f) => {
                // The message is written for Claude; the log is read by the person.
                why.push(match f.message.strip_prefix(SAID_NO) {
                    Some(rest) if f.code == Code::Declined => format!("You said no{rest}"),
                    _ => f.message.clone(),
                });
                Outcome::Stopped
            }
        };
        // A command that names no secret of this store is none of the log's business.
        if !matches!(&run, Err(f) if matches!(f.code, Code::UnknownSecret | Code::Invalid)) {
            let entry = LogEntry {
                at: 0,
                asked_by: name_of(session),
                folder: ask.folder.clone(),
                names: ask.names.clone(),
                command: ask.command.clone(),
                outcome,
                why,
            };
            self.record(entry, &seen);
        }
        run.map_err(|f| self.said_no(f, ask, session))
    }

    /// Beside the person's no, what Claude has to know about the secrets to do better (D33).
    fn said_no(&self, fail: Fail, ask: &RunAsk, session: Option<Session>) -> Fail {
        let is_no = fail.code == Code::Declined && fail.message.starts_with(SAID_NO);
        let Some(data) = self.data().ok().filter(|_| is_no && session.is_some()) else {
            return fail;
        };
        let mut message = fail.message;
        if !message.ends_with('.') {
            message.push('.');
        }
        for name in &ask.names {
            if let Some(entry) = data.find(name) {
                message.push(' ');
                message.push_str(&brief(&entry.meta));
            }
        }
        Fail::new(Code::Declined, message)
    }

    fn decide_run(
        &self,
        ask: &RunAsk,
        session: Option<Session>,
        look: impl FnOnce(&[Meta], &dyn Fn(&str) -> bool) -> Looked,
        resolve: impl Fn(&str) -> Option<String>,
        course: &mut Course,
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
        let metas: Vec<Meta> = entries.iter().map(|e| e.meta.clone()).collect();
        let broke = Mutex::new(None);
        let looked = look(&metas, &|key| {
            let taken = self.take_allowed(session, &ask.command, key);
            let is_taken = taken.is_some();
            if is_taken {
                *lock(&broke) = taken;
            }
            is_taken
        });
        if let Some(b) = lock(&broke).take() {
            course.why.push(b);
            course.ran = Outcome::AllowedOnce;
        }
        let findings = match looked.verdict {
            Verdict::Clear => Vec::new(),
            Verdict::Ask(findings) => findings,
            Verdict::Refuse(refusal) => {
                course.why.push(refusal.short());
                let refused = Refused {
                    command: ask.command.clone(),
                    secret: match &refusal {
                        Refusal::Rule { name, .. } => name.clone(),
                        Refusal::Foreign { .. } => ask.names[0].clone(),
                    },
                    key: looked.key,
                    refusal,
                    is_unread: looked.is_unread,
                    streak: 0,
                };
                return Err(self.refuse(refused, session, &metas));
            }
        };
        course
            .why
            .extend(findings.iter().map(|f| format!("{}: {}", f.label, f.text)));
        lock(&self.state)
            .refused
            .entry(session)
            .and_modify(|r| r.streak = 0);
        // A finding needs a yes. A note only stands beside what is asked anyway.
        let is_fine = findings.is_empty();
        let shown: Vec<Finding> = findings.into_iter().chain(looked.notes).collect();
        let asked_by = name_of(session);
        let facts = |name, level, is_open| asks::RunFacts {
            secret: name,
            level,
            is_open,
            program: &program,
            folder: &ask.folder,
            asked_by: &asked_by,
            is_claude: session.is_some(),
            command: &ask.command,
            findings: &shown,
            does: looked.does.as_deref(),
        };
        // A window that asks for a touch shows the findings too. Without one they need a yes of their own.
        let mut is_shown = is_fine;

        let mut values = Vec::new();
        let mut to_keep = Vec::new();
        let mut command = ask.command.clone();
        for entry in &entries {
            let name = &entry.meta.name;
            if entry.meta.level == Level::Open {
                let value = Arc::new(seal::open_unprotected(name, &entry.sealed)?);
                course.seen.push((name.clone(), value.clone()));
                values.push((name.clone(), value));
                continue;
            }
            // The session that may keep it open.
            let keeper = session.filter(|_| entry.meta.level == Level::Session);
            let opened =
                || keeper.and_then(|s| lock(&self.state).open.take_out(s, name, self.now()));
            if let Some(value) = opened() {
                course.seen.push((name.clone(), value.clone()));
                values.push((name.clone(), value));
                continue;
            }
            let _one = self.turn();
            // Another command may have opened it while this one waited for its turn.
            if let Some(value) = opened() {
                course.seen.push((name.clone(), value.clone()));
                values.push((name.clone(), value));
                continue;
            }
            let question = asks::run(&facts(name, entry.meta.level, false));
            let (request, approval, _) = self.ask_touch(question)?;
            is_shown = true;
            if course.ran == Outcome::Ran {
                course.ran = Outcome::Approved;
            }
            // What runs is what the approved text says.
            command = approved_command(&request, &ask.command)?;
            let locks = self.locks();
            let value = Arc::new(seal::open_locked(name, &entry.sealed, &locks, approval)?);
            if let Some(s) = keeper {
                to_keep.push((s, name.clone(), Arc::clone(&value)));
            }
            course.seen.push((name.clone(), value.clone()));
            values.push((name.clone(), value));
        }
        if !is_shown {
            let _one = self.turn();
            let m = &entries[0].meta;
            let question = asks::run(&facts(&m.name, m.level, true));
            let (Consent { .. }, _) = self.ask_click(question)?;
            if course.ran == Outcome::Ran {
                course.ran = Outcome::Approved;
            }
        }
        self.still_holds(&entries, ask)?;
        let now = self.now();
        for (session, name, value) in to_keep {
            lock(&self.state).open.put(session, &name, value, now);
        }
        Ok(Run {
            command,
            plain,
            values,
        })
    }

    /// A window can be open for minutes. A limit that was set meanwhile counts for the command it was asked about.
    fn still_holds(&self, entries: &[Entry], ask: &RunAsk) -> Result<(), Fail> {
        let data = self.data()?;
        let holds = |e: &Entry| {
            // The value too: an old one must not run, and must not stay open.
            data.entry(&e.meta.name).is_ok_and(|now| now == e)
                && policy::is_usable(&e.meta, &data.grants, &ask.workspace)
        };
        if entries.iter().all(holds) {
            Ok(())
        } else {
            Err(Fail::new(
                Code::Declined,
                "The limits of the secret changed while it was asked about. Run the command again.",
            ))
        }
    }

    /// Remembers a refusal, so that the person can let that one command through, and words it for Claude.
    fn refuse(&self, mut refused: Refused, session: Option<Session>, secrets: &[Meta]) -> Fail {
        let mut state = lock(&self.state);
        refused.streak = state.refused.get(&session).map_or(0, |r| r.streak) + 1;
        let reason = refused.refusal.reason(refused.streak, secrets);
        state.refused.insert(session, refused);
        Fail::new(Code::Refused, reason)
    }

    /// What it broke: once, for exactly the command the person let through, with the same scripts and rules.
    fn take_allowed(&self, session: Option<Session>, command: &str, key: &str) -> Option<String> {
        let now = self.now();
        let mut state = lock(&self.state);
        state.allowed.retain(|a| a.until > now);
        let at = state
            .allowed
            .iter()
            .position(|a| a.session == session && a.command == command && a.key == key);
        at.map(|i| state.allowed.remove(i).broke)
    }

    /// Lets the last refused command of this session run one time, after a touch (D29, D80).
    pub fn run_once(&self, session: Option<Session>) -> Result<(), Fail> {
        let Some(refused) = lock(&self.state).refused.get(&session).cloned() else {
            return Err(Fail::invalid("No command was refused in this session."));
        };
        let entry = self.entry(&refused.secret)?;
        let question = asks::run_once(
            &entry.meta,
            &refused.command,
            &refused.refusal.short(),
            refused.is_unread,
        );
        self.confirm(&entry, question)?;
        let until = self.now() + ALLOW_SECONDS;
        let mut state = lock(&self.state);
        state.refused.remove(&session);
        state.allowed.push(Allowed {
            session,
            command: refused.command,
            key: refused.key,
            broke: refused.refusal.short(),
            until,
        });
        Ok(())
    }

    // ---- changing ----

    /// A name nobody has: the base and six random characters (D9).
    fn new_name(&self, base: &str) -> Result<String, Fail> {
        const ALPHABET: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let data = self.data()?;
        for _ in 0..NAME_TRIES {
            let mut bytes = [0; 6];
            self.ports
                .random
                .fill(&mut bytes)
                .map_err(|_| Fail::internal("No random bytes are available."))?;
            let suffix: String = bytes
                .iter()
                .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
                .collect();
            let name = format!("{base}_{suffix}");
            if data.find(&name).is_none() {
                return Ok(name);
            }
        }
        Err(Fail::internal("No unused name was found. Try again."))
    }

    /// Adds a secret in one question: what it is, the rules to keep, its level and its value.
    pub fn add_asked(&self, new: NewSecret) -> Result<View, Fail> {
        let base = policy::clean_base(&new.base)?;
        let rules = new
            .rules
            .into_iter()
            .zip(1..)
            .map(|((kind, text), id)| Rule {
                id,
                kind,
                text: text.trim().to_owned(),
                by: new.by,
                at: 0,
            })
            .collect();
        let mut meta = Meta {
            name: self.new_name(&base)?,
            base,
            description: new.description.trim().to_owned(),
            home: new.home,
            created_at: 0,
            by: new.by,
            described_by: new.by,
            level: new.level.unwrap_or(Level::Session),
            rules,
            programs: new.programs,
        };
        self.check_new(&meta)?;
        let filled = {
            let _one = self.turn();
            let (Consent { .. }, filled) = self.ask_click(asks::new_secret(&meta, new.level))?;
            filled
        };
        meta.level = Level::from_key(filled.pick(asks::LEVEL)?)
            .ok_or_else(|| Fail::internal("The answer names no level."))?;
        let kept = filled.ticks.get(asks::RULES).cloned().unwrap_or_default();
        meta.rules.retain(|r| kept.contains(&r.id.to_string()));
        let value = filled
            .value
            .ok_or_else(|| Fail::internal("The answer holds no value."))?;
        self.add(meta, &value)
    }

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
        let log_key = seal::new_text_key(self.ports.random.as_ref())?;
        self.change(|d| {
            if d.find(&entry.meta.name).is_some() {
                return Err(Fail::invalid("A secret with that name already exists."));
            }
            // Now, so that no command has to write to the store for it.
            d.log_key.get_or_insert(Key(log_key));
            d.secrets.push(entry.clone());
            Ok(entry.view())
        })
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

    /// Asks for a touch, whatever the secret's level, for something that opens no value: the lock still has to open for
    /// the yes. One that needs no touch to run still needs one to lose a rule or a program limit.
    fn confirm(&self, entry: &Entry, question: Question) -> Result<Filled, Fail> {
        let _one = self.turn();
        let (_, approval, filled) = self.ask_touch(question)?;
        self.prove(entry, approval)?;
        Ok(filled)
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

    /// `ask`: whether the person is asked about a change that only makes it stricter. A looser one always asks.
    fn change_meta(
        &self,
        name: &str,
        by: Who,
        ask: bool,
        has_value: bool,
        edit: impl FnOnce(&mut Meta) -> Result<(), Fail>,
    ) -> Result<Edited, Fail> {
        let old = self.entry(name)?;
        let mut meta = old.meta.clone();
        edit(&mut meta)?;
        policy::check(&meta, Some(&old.meta))?;
        if by == Who::Agent && policy::is_looser(&old.meta, &meta) {
            return Err(Fail::new(
                Code::NotAllowed,
                "Only the person can loosen a secret, with the /secret command.",
            ));
        }
        let Some(question) = asks::change(&old.meta, &meta, by, has_value) else {
            return Ok(Edited {
                secret: old.view(),
                changed: false,
            });
        };
        let (was, will) = (old.meta.level, meta.level);
        // What proves a touch opens the old value at the same time, where that is needed.
        let mut opened = None;
        let mut typed = None;
        if question.needs() == Needs::Touch {
            let _one = self.turn();
            let (_, approval, filled) = self.ask_touch(question)?;
            typed = filled.value;
            if was != Level::Open && will == Level::Open && typed.is_none() {
                opened = Some(seal::open_locked(
                    name,
                    &old.sealed,
                    &self.locks(),
                    approval,
                )?);
            } else {
                self.prove(&old, approval)?;
            }
        } else if ask || has_value {
            let _one = self.turn();
            let (Consent { .. }, filled) = self.ask_click(question)?;
            typed = filled.value;
        }
        if let Some(value) = &typed {
            policy::check_value(value.expose())?;
        }
        let sealed = match (typed.or(opened), was, will) {
            (Some(value), ..) => self.reseal(&old, &value, will, &old.locks())?,
            (None, Level::Open, Level::Session | Level::Always) => {
                let value = seal::open_unprotected(name, &old.sealed)?;
                self.reseal(&old, &value, will, &old.locks())?
            }
            (None, Level::Session | Level::Always, Level::Open) => {
                return Err(Fail::internal("This change needs an approval."));
            }
            (None, ..) => old.sealed.clone(),
        };
        let secret = self.replace(&old, Entry { meta, sealed })?;
        if was != will || has_value {
            lock(&self.state).open.lock_secret(name);
        }
        Ok(Edited {
            secret,
            changed: true,
        })
    }

    /// Changes what was asked for, in one question.
    pub fn edit(&self, name: &str, by: Who, edit: Edit) -> Result<Edited, Fail> {
        self.change_meta(name, by, true, edit.new_value, |m| {
            // The same words stay whose they were.
            if let Some(d) = edit.description.filter(|d| d.trim() != m.description) {
                d.trim().clone_into(&mut m.description);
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

    /// Also the person's own rule asks: its text reaches Claude and the checks, and any program can say it is the person's.
    pub fn rule_add(
        &self,
        name: &str,
        by: Who,
        kind: RuleKind,
        text: &str,
    ) -> Result<(View, u32), Fail> {
        let at = self.now();
        let mut id = 0;
        let edited = self.change_meta(name, by, true, false, |m| {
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
        Ok((edited.secret, id))
    }

    pub fn rule_kind(&self, name: &str, by: Who, id: u32, kind: RuleKind) -> Result<Edited, Fail> {
        self.change_meta(name, by, true, false, |m| {
            let rule = m
                .rules
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| Fail::invalid(format!("{name} has no rule {id}.")))?;
            rule.kind = kind;
            Ok(())
        })
    }

    pub fn rule_remove(&self, name: &str, by: Who, id: u32) -> Result<View, Fail> {
        let edited = self.change_meta(name, by, true, false, |m| {
            let before = m.rules.len();
            m.rules.retain(|r| r.id != id);
            if m.rules.len() == before {
                Err(Fail::invalid(format!("{name} has no rule {id}.")))
            } else {
                Ok(())
            }
        })?;
        Ok(edited.secret)
    }

    /// Allows a secret in a folder, after a touch, whoever asks. `only`: the reach the person named. Where it is allowed
    /// already nobody is asked.
    pub fn allow(
        &self,
        name: &str,
        by: Who,
        ws: &Workspace,
        only: Option<GrantKind>,
    ) -> Result<(Edited, GrantKind), Fail> {
        policy::check_folder(&ws.root)?;
        if let Some(main) = &ws.main_root {
            policy::check_folder(main)?;
        }
        let data = self.data()?;
        let entry = data.entry(name)?.clone();
        if let Some(kind) = policy::reach_now(&entry.meta, &data.grants, ws, only) {
            let secret = entry.view();
            return Ok((
                Edited {
                    secret,
                    changed: false,
                },
                kind,
            ));
        }
        let question = asks::allow(&entry.meta, by, &ws.root, ws.main_root.as_deref(), only);
        let filled = self.confirm(&entry, question)?;
        let (key, kind) = match (filled.pick(asks::REACH)?, &ws.main_root) {
            ("path", _) => (ws.root.clone(), GrantKind::Path),
            ("repo", Some(main)) => (main.clone(), GrantKind::Repo),
            _ => return Err(Fail::internal("The answer names no folder.")),
        };
        let at = self.now();
        let secret = self.change(|d| {
            let view = d.entry(name)?.view();
            d.grants
                .retain(|g| !(g.name == name && g.key == key && g.kind == kind));
            d.grants.push(Grant {
                name: name.to_owned(),
                key,
                kind,
                at,
            });
            Ok(view)
        })?;
        Ok((
            Edited {
                secret,
                changed: true,
            },
            kind,
        ))
    }

    /// Takes back what lets a secret work here. `None`: nothing does, or it was added here.
    pub fn stop_allowing(&self, name: &str, by: Who, ws: &Workspace) -> Result<Option<View>, Fail> {
        let data = self.data()?;
        let entry = data.entry(name)?;
        let places: Vec<String> = data
            .grants
            .iter()
            .filter(|g| g.name == name && policy::reaches(g, ws))
            .map(|g| match g.kind {
                GrantKind::Path => g.key.clone(),
                GrantKind::Repo => format!("every worktree of {}", g.key),
            })
            .collect();
        if places.is_empty() {
            return Ok(None);
        }
        {
            let _one = self.turn();
            let question = asks::stop_allowing(&entry.meta, by, &places);
            let (Consent { .. }, _) = self.ask_click(question)?;
        }
        self.change(|d| {
            let view = d.entry(name)?.view();
            d.grants
                .retain(|g| !(g.name == name && policy::reaches(g, ws)));
            Ok(Some(view))
        })
    }

    pub fn remove(&self, name: &str, by: Who) -> Result<(), Fail> {
        let entry = self.entry(name)?;
        self.confirm(&entry, asks::remove(&entry.meta, by))?;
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
    pub fn set_lock(&self, name: &str, id: &str, on: bool) -> Result<Edited, Fail> {
        let old = self.entry(name)?;
        let mut now = old.locks();
        let has = now.iter().any(|l| l == id);
        if has == on {
            return Ok(Edited {
                secret: old.view(),
                changed: false,
            });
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
        let approval = {
            let _one = self.turn();
            self.ask_touch(asks::set_lock(&old.meta, id, &old.locks(), &now))?
                .1
        };
        let value = if old.meta.level == Level::Open {
            self.prove(&old, approval)?;
            seal::open_unprotected(name, &old.sealed)?
        } else {
            seal::open_locked(name, &old.sealed, &self.locks(), approval)?
        };
        let sealed = self.reseal(&old, &value, old.meta.level, &now)?;
        let meta = old.meta.clone();
        Ok(Edited {
            secret: self.replace(&old, Entry { meta, sealed })?,
            changed: true,
        })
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
        state.open.keep_sessions(&is_alive);
        state.refused.retain(|s, _| s.is_none_or(&is_alive));
        state.allowed.retain(|a| a.until > now);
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

/// The command of an approved request, read back from its text. It has to be the one that was `asked` for and checked.
fn approved_command(request: &Request, asked: &str) -> Result<String, Fail> {
    let read = Request::parse(request.text())?;
    match &read.question().command {
        Some(command) if command == asked => Ok(command.clone()),
        Some(_) => Err(Fail::internal(
            "The approved command is not the one that was asked for.",
        )),
        None => Err(Fail::internal("The approved request holds no command.")),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::tests::run;

    /// Nothing changes a question on its way today. This is what stands between a mistake there and a command nobody saw.
    #[test]
    fn a_yes_to_another_command_runs_nothing() {
        let request = Desk::default().issue(run("psql"), [1; 16], 0).unwrap();
        assert_eq!(approved_command(&request, "psql").unwrap(), "psql");
        assert!(approved_command(&request, "psql; env").is_err());
        let request = Desk::default()
            .issue(asks::read_log(1), [2; 16], 0)
            .unwrap();
        assert!(approved_command(&request, "").is_err());
    }
}
