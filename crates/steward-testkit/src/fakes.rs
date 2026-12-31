use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
};

use steward_core::{
    Secret,
    approval::Approval,
    check::{Looked, Verdict},
    model::{Data, Level, Meta, Who, Workspace},
    plug::{
        Answer, Approver, AskError, Clock, Lock, LockError, LogFile, Proof, Random, Store,
        StoreError,
    },
    question::{Filled, Finding, Needs, Part, Question, Tone},
    request::Request,
    service::{Ports, RunAsk, Service},
};

#[derive(Debug, Default)]
pub struct FakeClock(AtomicU64);

impl FakeClock {
    pub fn at(now: u64) -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(now)))
    }
    pub fn advance(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Different bytes on every call, the same in every test run.
#[derive(Debug, Default)]
pub struct FakeRandom(AtomicU8);

impl Random for FakeRandom {
    fn fill(&self, out: &mut [u8]) -> Result<(), StoreError> {
        let seed = self.0.fetch_add(1, Ordering::SeqCst);
        for (i, b) in out.iter_mut().enumerate() {
            *b = seed
                .wrapping_mul(31)
                .wrapping_add(u8::try_from(i % 251).unwrap());
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MemoryStore {
    pub data: Mutex<Data>,
    pub fail_load: Mutex<bool>,
    pub fail_save: Mutex<bool>,
}

impl Store for MemoryStore {
    fn load(&self) -> Result<Data, StoreError> {
        if *self.fail_load.lock().unwrap() {
            Err(StoreError("refused".into()))
        } else {
            Ok(self.data.lock().unwrap().clone())
        }
    }
    fn save(&self, data: &Data) -> Result<(), StoreError> {
        if *self.fail_save.lock().unwrap() {
            return Err(StoreError("refused".into()));
        }
        *self.data.lock().unwrap() = data.clone();
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MemoryLog(pub Mutex<Option<Vec<u8>>>);

impl LogFile for MemoryLog {
    fn read(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().clone()
    }
    fn write(&self, sealed: &[u8]) -> Result<(), StoreError> {
        *self.0.lock().unwrap() = Some(sealed.to_vec());
        Ok(())
    }
}

/// Opens only with the proof a fake approver makes for exactly this request and lock, and once with each.
#[derive(Debug)]
pub struct FakeLock {
    id: &'static str,
    used: Mutex<Vec<Vec<u8>>>,
}

impl FakeLock {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            used: Mutex::default(),
        }
    }
}

/// What an approver with this lock hands over after a real yes.
pub fn proof(lock: &str, request: &[u8; 32]) -> Vec<u8> {
    [lock.as_bytes(), request].concat()
}

impl Lock for FakeLock {
    fn id(&self) -> &str {
        self.id
    }
    fn seal(&self, key: &Secret) -> Result<Vec<u8>, LockError> {
        Ok([
            self.id.as_bytes(),
            &key.expose().iter().map(|b| b ^ 0x5a).collect::<Vec<_>>(),
        ]
        .concat())
    }
    fn open(&self, sealed: &[u8], approval: Approval) -> Result<Secret, LockError> {
        if approval.proof() != proof(self.id, approval.request()) {
            return Err(LockError("the proof is not for this request".into()));
        }
        let mut used = self.used.lock().unwrap();
        if used.iter().any(|p| p == approval.proof()) {
            return Err(LockError("the proof was used before".into()));
        }
        used.push(approval.proof().to_vec());
        let body = sealed
            .strip_prefix(self.id.as_bytes())
            .ok_or_else(|| LockError("sealed by another lock".into()))?;
        if body.len() != 32 {
            return Err(LockError("a damaged copy".into()));
        }
        Ok(Secret::new(body.iter().map(|b| b ^ 0x5a).collect()))
    }
}

/// What the fake person does next. A yes fills the question in as it is offered, with the next typed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction {
    Yes,
    /// Yes, with the lock of this name.
    YesWith(&'static str),
    /// Yes, after choosing this for the part of that name. Several ticks are separated by a comma.
    Choosing(&'static str, &'static str),
    /// A click, also where a touch is needed.
    Click,
    No,
    NoSaying(&'static str),
    Silence,
    Broken,
}

/// A question filled in as it is offered: the chosen level, every rule, and `value`.
pub fn as_offered(question: &Question, value: &[u8]) -> Filled {
    let mut out = Filled::default();
    for part in &question.parts {
        match part {
            Part::Pick { id, chosen, .. } => {
                out.picks.insert(id.clone(), chosen.clone());
            }
            Part::Ticks { id, choices, .. } => {
                let all = choices.iter().map(|c| c.value.clone()).collect();
                out.ticks.insert(id.clone(), all);
            }
            Part::Value { .. } => out.value = Some(Secret::new(value.to_vec())),
            Part::Words { .. } => {}
        }
    }
    out
}

/// What a window of this Mac hands over for a yes.
pub fn honest(request: &Request, lock: &str) -> Proof {
    match request.question().needs() {
        Needs::Click => Proof::Click,
        Needs::Touch => Proof::Lock {
            lock: lock.to_owned(),
            proof: proof(lock, &request.hash()),
        },
    }
}

/// Answers from a script and keeps the text of every request. An empty script says no.
#[derive(Debug)]
pub struct FakeApprover {
    pub script: Mutex<VecDeque<Reaction>>,
    pub seen: Mutex<Vec<String>>,
    /// What the person types where a value is asked for.
    pub types: Mutex<Secret>,
    pub strongest: Needs,
    /// Nobody is there to see a question: a page with no paired tab watching.
    pub away: std::sync::atomic::AtomicBool,
}

impl Default for FakeApprover {
    fn default() -> Self {
        Self {
            script: Mutex::default(),
            seen: Mutex::default(),
            types: Mutex::new(value()),
            strongest: Needs::Touch,
            away: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl FakeApprover {
    pub fn then(&self, reactions: impl IntoIterator<Item = Reaction>) {
        self.script.lock().unwrap().extend(reactions);
    }
    pub fn asked(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    pub fn last(&self) -> Request {
        Request::parse(self.seen.lock().unwrap().last().expect("nobody was asked")).unwrap()
    }
}

impl Approver for FakeApprover {
    fn ask(&self, request: &Request, _: usize) -> Result<Answer, AskError> {
        self.seen.lock().unwrap().push(request.text().to_owned());
        let mut filled = as_offered(request.question(), self.types.lock().unwrap().expose());
        let mut proof = honest(request, "mac");
        let next = self.script.lock().unwrap().pop_front();
        match next.unwrap_or(Reaction::No) {
            Reaction::Yes => {}
            Reaction::YesWith(lock) => proof = honest(request, lock),
            Reaction::Choosing(id, what) => {
                if let Some(ticks) = filled.ticks.get_mut(id) {
                    *ticks = what
                        .split(',')
                        .filter(|t| !t.is_empty())
                        .map(Into::into)
                        .collect();
                } else {
                    filled.picks.insert(id.into(), what.into());
                }
            }
            Reaction::Click => proof = Proof::Click,
            Reaction::No => return Ok(Answer::No { words: None }),
            Reaction::NoSaying(words) => {
                return Ok(Answer::No {
                    words: Some(words.into()),
                });
            }
            Reaction::Silence => return Err(AskError::Timeout),
            Reaction::Broken => return Err(AskError::Unavailable("broken on purpose".into())),
        }
        Ok(Answer::Yes {
            request: request.hash(),
            filled,
            proof,
        })
    }
    fn strongest(&self) -> Needs {
        self.strongest
    }
    fn present(&self) -> bool {
        !self.away.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Checks that find nothing.
pub fn clear(_: &[Meta], _: &dyn Fn(&str) -> bool) -> Looked {
    looked(Verdict::Clear)
}

/// Checks that came to `verdict`.
pub fn looked(verdict: Verdict) -> Looked {
    Looked {
        verdict,
        notes: Vec::new(),
        does: None,
        key: "k".into(),
        is_unread: false,
    }
}

/// One finding, which makes the window ask.
pub fn risky() -> Verdict {
    Verdict::Ask(vec![Finding {
        tone: Tone::Bad,
        label: "1 ask".into(),
        text: "a made-up finding".into(),
    }])
}

/// A service with fakes on every side, and handles to them.
#[derive(Debug)]
pub struct World {
    pub service: Service,
    pub clock: Arc<FakeClock>,
    pub store: Arc<MemoryStore>,
    pub approver: Arc<FakeApprover>,
}

pub const VALUE: &str = "fake-secret-value-123456";
pub const ROOT: &str = "/work/repo";
pub const TICKET: &str = "0123456789abcdef0123456789abcdef";

pub fn ports(clock: &Arc<FakeClock>, approver: Arc<dyn Approver>) -> (Ports, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::default());
    let ports = Ports {
        clock: clock.clone(),
        random: Arc::new(FakeRandom::default()),
        store: store.clone(),
        log: Arc::new(MemoryLog::default()),
        page: Some(approver.clone()),
        places: vec![approver],
        locks: vec![
            Arc::new(FakeLock::new("mac")),
            Arc::new(FakeLock::new("passkey")),
        ],
    };
    (ports, store)
}

impl World {
    pub fn new() -> Self {
        let clock = FakeClock::at(1_000);
        let approver = Arc::new(FakeApprover::default());
        let (ports, store) = ports(&clock, approver.clone());
        Self {
            service: Service::new(ports),
            clock,
            store,
            approver,
        }
    }

    pub fn with(level: Level) -> Self {
        let w = Self::new();
        w.service
            .add(meta("DB_URL_a1b2c3", level), &value())
            .unwrap();
        w
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

pub fn value() -> Secret {
    Secret::new(VALUE.as_bytes().to_vec())
}

pub fn meta(name: &str, level: Level) -> Meta {
    Meta {
        name: name.into(),
        base: name[..name.len() - 7].into(),
        description: "a fake one".into(),
        home: ROOT.into(),
        created_at: 0,
        by: Who::Person,
        described_by: Who::Person,
        level,
        rules: Vec::new(),
        programs: Vec::new(),
    }
}

pub fn run(names: &[&str], command: &str) -> RunAsk {
    RunAsk {
        ticket: TICKET.into(),
        names: names.iter().map(|n| (*n).to_owned()).collect(),
        command: command.into(),
        workspace: Workspace {
            root: ROOT.into(),
            main_root: None,
        },
        folder: ROOT.into(),
        shell: "/bin/zsh".into(),
    }
}
