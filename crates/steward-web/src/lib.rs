//! The localhost page as a place (D81, D143): questions are shown in a browser tab, and answered there.
//!
//! The server listens on loopback, on a port the system picks at each start and keeps while it runs (D160). It starts
//! when the person opens the page or a question waits for it, and runs until the Mac sleeps (D157). A request reaches
//! the page only through the guards in `serve.rs`. A no counts from any tab of a link; a yes only from a tab a passkey
//! paired, signed by that tab's own key, which lives in the tab's memory only (`pair.rs`, D161).

mod endpoints;
mod page;
mod pair;
mod reach;
mod serve;

use std::{
    fmt,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use p256::ecdsa::VerifyingKey;
use steward_core::{
    approval::{ASK_SECONDS, IDLE_SECONDS},
    plug::{Answer, Approver, AskError, Clock, Proof, Random},
    question::{Filled, Needs, Part},
    request::Request,
    sheet::Sheet,
};
use steward_wire::{Asked, Choices, Event, Gone, PageAnswer, Paint, Taken, VERSION};

pub use endpoints::CODE_SECONDS;
pub use page::inline_hashes;
pub use pair::{PasskeyKey, Passkeys, signed_yes};
pub use reach::{Reach, is_loopback_host};

/// How often a waiting question looks at the clock.
const TICK: Duration = Duration::from_millis(200);
/// Links kept while the server runs. Each `/secret page` makes one; an unpaired one goes first.
const LINKS_MAX: usize = 32;

/// A link to the page. Its key works from the first origin that uses it, and as long as the server runs.
#[derive(Clone)]
pub struct Link {
    base: String,
    key: String,
}

impl Link {
    /// The page, with the key after `#`: a browser never sends that part to a server or in a `Referer`.
    pub fn url(&self) -> String {
        format!("{}/#t={}", self.base, self.key)
    }
    /// The origin of the page, without the key.
    pub fn base(&self) -> &str {
        &self.base
    }
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Link")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// The page as a place.
#[derive(Debug)]
pub struct WebPlace {
    shared: Arc<Shared>,
}

#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) reach: Reach,
    clock: Arc<dyn Clock>,
    random: Arc<dyn Random>,
    pub(crate) passkeys: Arc<dyn Passkeys>,
    pub(crate) policy: String,
    pub(crate) state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) open: Vec<Waiting>,
    pub(crate) links: Vec<LinkKey>,
    pub(crate) running: Option<serve::Running>,
    /// When something last happened on the page, by the clock of the core.
    pub(crate) active: u64,
}

#[derive(Debug)]
pub(crate) struct Waiting {
    hash: [u8; 32],
    pub(crate) asked: Asked,
    outcome: Option<Outcome>,
}

#[derive(Debug)]
enum Outcome {
    /// A paired tab's signed yes, and what it filled in. The core checks that against the question.
    Yes(Filled),
    No(Option<String>),
}

pub(crate) struct LinkKey {
    pub(crate) key: [u8; 32],
    /// The origin that first used it. Once set, the key works from there only (D147).
    pub(crate) origin: Option<String>,
    /// The challenge for making a passkey, and until when it holds. Used once.
    pub(crate) passkey_challenge: Option<([u8; 32], u64)>,
    /// The challenge for pairing, the tab key it is made of, and until when it holds. Used once.
    pub(crate) pair_challenge: Option<([u8; 32], VerifyingKey, u64)>,
    /// The key of the tab a passkey paired. Its yeses are signed with it.
    pub(crate) tab: Option<VerifyingKey>,
    /// The id of the passkey that paired it: once that passkey is removed, the tab is not paired any more.
    pub(crate) paired_by: Option<Vec<u8>>,
    /// Event streams open on this link.
    pub(crate) watching: usize,
    /// The code the person typed while the Mac asked about a new passkey (D154), as letters and digits, with the id of
    /// the passkey the tab made: it counts for that passkey only.
    pub(crate) typed_code: Option<(String, String)>,
}

impl LinkKey {
    fn new(key: [u8; 32]) -> Self {
        Self {
            key,
            origin: None,
            passkey_challenge: None,
            pair_challenge: None,
            tab: None,
            paired_by: None,
            watching: 0,
            typed_code: None,
        }
    }
}

impl fmt::Debug for LinkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkKey")
            .field("origin", &self.origin)
            .field("paired", &self.tab.is_some())
            .finish_non_exhaustive()
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the page gets of a request: the core's own sheet, field for field, and its colours. A field the page does not
/// know makes it unshowable (`deny_unknown_fields`), never a gap.
pub fn asked(request: &Request) -> Result<Asked, AskError> {
    let unshowable = || AskError::Unavailable("the request cannot be shown on the page".into());
    let core = serde_json::to_value(Sheet::of(request)).map_err(|_| unshowable())?;
    let sheet: steward_wire::Sheet = serde_json::from_value(core).map_err(|_| unshowable())?;
    let colors = sheet
        .body
        .as_deref()
        .map(|b| steward_paint::paint(b, &sheet.secret))
        .unwrap_or_default()
        .into_iter()
        .map(|steward_paint::Span(at, len, kind)| Paint(at, len, kind_of(kind)))
        .collect();
    Ok(Asked {
        id: hex(&request.hash()),
        expires: request.expires(),
        sheet,
        colors,
    })
}

fn kind_of(kind: steward_paint::Kind) -> steward_wire::Kind {
    use steward_paint::Kind as P;
    use steward_wire::Kind as W;
    match kind {
        P::Program => W::Program,
        P::Flag => W::Flag,
        P::Text => W::Text,
        P::Variable => W::Variable,
        P::Operator => W::Operator,
        P::Comment => W::Comment,
        P::Secret => W::Secret,
    }
}

impl WebPlace {
    pub fn new(
        reach: Reach,
        clock: Arc<dyn Clock>,
        random: Arc<dyn Random>,
        passkeys: Arc<dyn Passkeys>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                reach,
                clock,
                random,
                passkeys,
                policy: page::policy(),
                state: Mutex::default(),
                changed: Condvar::new(),
            }),
        }
    }

    /// Starts the page if it is not running, and makes a new link to it (`/secret page`).
    pub fn open(&self) -> Result<Link, AskError> {
        let mut state = self.shared.lock();
        self.shared.run(&mut state)?;
        state.active = self.shared.now();
        drop(state);
        self.link()
            .ok_or_else(|| AskError::Unavailable("no link could be made".into()))
    }

    /// A new link while the server runs, for one tab. `None` when it does not run, or no key could be made.
    pub fn link(&self) -> Option<Link> {
        let mut key = [0u8; 32];
        self.shared.random.fill(&mut key).ok()?;
        let mut state = self.shared.lock();
        let port = state.running.as_ref()?.port;
        if state.links.len() >= LINKS_MAX {
            // Asking for links never pushes out one a tab opened while another was never used.
            let unused = state.links.iter().position(|l| l.origin.is_none());
            let unpaired = state.links.iter().position(|l| l.tab.is_none());
            state.links.remove(unused.or(unpaired).unwrap_or(0));
        }
        state.links.push(LinkKey::new(key));
        Some(Link {
            base: self.shared.reach.base(port),
            key: B64URL.encode(key),
        })
    }

    /// Tells every tab how many passkeys may pair it now. The program calls it after it removed them; the page calls it
    /// itself after one was added.
    pub fn passkeys_changed(&self) {
        self.shared.passkeys_changed();
    }

    /// How many questions wait for the page.
    pub fn asking(&self) -> usize {
        self.shared.lock().open.len()
    }

    /// The port the server listens on, while it runs.
    pub fn port(&self) -> Option<u16> {
        self.shared.lock().running.as_ref().map(|r| r.port)
    }

    /// Whether a paired tab has the page open: `/secret page` then opens no other one (D161).
    pub fn watched(&self) -> bool {
        self.shared.present()
    }

    /// The Mac slept (D157): the server stops, and its links and their pairings are forgotten (D156). A question still
    /// waiting ends as no answer.
    pub fn slept(&self) {
        let mut state = self.shared.lock();
        if let Some(running) = state.running.take() {
            running.stop();
        }
        state.links.clear();
        for waiting in &mut state.open {
            waiting.outcome.get_or_insert(Outcome::No(None));
        }
        drop(state);
        self.shared.changed.notify_all();
    }
}

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        // A thread that panicked while holding the lock left nothing half-done that a refusal would not cover.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn now(&self) -> u64 {
        self.clock.now()
    }

    /// A tab paired by a passkey that is gone is not paired any more; every tab hears the new count.
    pub(crate) fn passkeys_changed(&self) {
        let listed: Vec<Vec<u8>> = self.passkeys.list().into_iter().map(|k| k.id).collect();
        let count = u32::try_from(listed.len()).unwrap_or(u32::MAX);
        let mut state = self.lock();
        for link in &mut state.links {
            if link
                .paired_by
                .as_ref()
                .is_some_and(|id| !listed.contains(id))
            {
                link.tab = None;
                link.paired_by = None;
            }
        }
        serve::send(&mut state, &Event::Passkeys { v: VERSION, count });
    }

    /// A stream on this link opened or ended.
    pub(crate) fn watch(&self, link: &[u8; 32], opened: bool) {
        let mut state = self.lock();
        if let Some(l) = state.links.iter_mut().find(|l| l.key == *link) {
            l.watching = if opened {
                l.watching.saturating_add(1)
            } else {
                l.watching.saturating_sub(1)
            };
        }
    }

    /// Someone sees the page: a paired tab has its event stream open (D158).
    fn present(&self) -> bool {
        let state = self.lock();
        state.running.is_some()
            && state
                .links
                .iter()
                .any(|l| l.watching > 0 && l.tab.is_some())
    }

    pub(crate) fn random<const N: usize>(&self) -> Option<[u8; N]> {
        let mut out = [0u8; N];
        self.random.fill(&mut out).ok()?;
        Some(out)
    }

    /// Starts the server unless it runs.
    fn run(self: &Arc<Self>, state: &mut State) -> Result<(), AskError> {
        if state.running.is_none() {
            let running = serve::start(self)
                .map_err(|()| AskError::Unavailable("the page could not be started".into()))?;
            state.running = Some(running);
        }
        Ok(())
    }

    /// Records a tab's answer. What a tab cannot prove is a no.
    pub(crate) fn take(&self, link: &[u8; 32], answer: PageAnswer) -> Taken {
        if answer.v != VERSION {
            return Taken::Unknown;
        }
        let mut state = self.lock();
        let tab = state
            .links
            .iter()
            .find(|l| l.key == *link)
            .and_then(|l| l.tab);
        let Some(waiting) = state
            .open
            .iter_mut()
            .find(|w| w.outcome.is_none() && w.asked.id == answer.id)
        else {
            return Taken::Unknown;
        };
        let taken = if answer.yes {
            if waiting.asked.sheet.needs != steward_wire::Needs::Click {
                return Taken::TooWeak;
            }
            let choices = Choices {
                picks: answer.picks,
                ticks: answer.ticks,
            };
            let signed = tab.is_some_and(|tab| {
                pair::yes_holds(&tab, &waiting.hash, &choices, answer.sig.as_deref())
            });
            if signed {
                // No value comes from the page: the core refuses a question that takes one before it gets here.
                waiting.outcome = Some(Outcome::Yes(Filled {
                    picks: choices.picks,
                    ticks: choices.ticks,
                    value: None,
                }));
                Taken::Taken
            } else {
                // Not paired, or not signed for this request by this tab: the yes ends the question as a no. Whoever
                // can post a yes could post a no as well.
                waiting.outcome = Some(Outcome::No(None));
                Taken::Unknown
            }
        } else {
            // Words reach Claude as the person's: only from a paired tab that signed them for this request. A no without
            // them still counts from any link.
            let words = answer.words.filter(|w| !w.trim().is_empty()).filter(|w| {
                tab.is_some_and(|tab| {
                    pair::words_hold(&tab, &waiting.hash, w, answer.sig.as_deref())
                })
            });
            waiting.outcome = Some(Outcome::No(words));
            Taken::Taken
        };
        drop(state);
        self.changed.notify_all();
        taken
    }

    fn ask(self: &Arc<Self>, request: &Request) -> Result<Answer, AskError> {
        let question = request.question();
        if question.needs() > Needs::Click {
            return Err(AskError::Unavailable(
                "the page cannot give the yes this needs".into(),
            ));
        }
        if question
            .parts
            .iter()
            .any(|p| matches!(p, Part::Value { .. }))
        {
            return Err(AskError::Unavailable(
                "a value is typed on this Mac only".into(),
            ));
        }
        let asked = asked(request)?;
        let hash = request.hash();
        {
            let mut state = self.lock();
            if state.open.iter().any(|w| w.hash == hash) {
                return Err(AskError::Unavailable(
                    "this request is asked already".into(),
                ));
            }
            self.run(&mut state)?;
            state.active = self.now();
            state.open.push(Waiting {
                hash,
                asked: asked.clone(),
                outcome: None,
            });
            serve::send(
                &mut state,
                &Event::Asked {
                    v: VERSION,
                    question: asked,
                },
            );
        }
        let (mut state, outcome) = self.wait(&hash, request.expires());
        // Taken out under the same lock that saw the outcome: no second answer finds it.
        state.open.retain(|w| w.hash != hash);
        let why = if outcome.is_ok() {
            Gone::Answered
        } else {
            Gone::Expired
        };
        serve::send(
            &mut state,
            &Event::Gone {
                v: VERSION,
                id: hex(&hash),
                why,
            },
        );
        // The server stays until the Mac sleeps (D157).
        state.active = self.now();
        drop(state);
        match outcome? {
            // The page's own check stands behind it: a signature by a tab key a passkey vouched for, over this
            // request's hash. Not a click that only came over the wire.
            Outcome::Yes(filled) => Ok(Answer::Yes {
                request: hash,
                filled,
                proof: Proof::Click,
            }),
            Outcome::No(words) => Ok(Answer::No { words }),
        }
    }

    /// Until the page answers, the request ends, or nothing happened on the page for [`IDLE_SECONDS`]. An open event
    /// stream counts as something happening: a tab shows the question. [`ASK_SECONDS`] of real time bounds it too, in
    /// case the clock stands still.
    fn wait(
        &self,
        hash: &[u8; 32],
        expires: u64,
    ) -> (MutexGuard<'_, State>, Result<Outcome, AskError>) {
        let started = Instant::now();
        let mut state = self.lock();
        loop {
            if let Some(w) = state.open.iter_mut().find(|w| &w.hash == hash)
                && let Some(outcome) = w.outcome.take()
            {
                return (state, Ok(outcome));
            }
            let now = self.now();
            if state.running.as_ref().is_some_and(serve::Running::watched) {
                state.active = now;
            }
            if now > expires
                || now.saturating_sub(state.active) > IDLE_SECONDS
                || started.elapsed() > Duration::from_secs(ASK_SECONDS)
            {
                return (state, Err(AskError::Timeout));
            }
            state = self
                .changed
                .wait_timeout(state, TICK)
                .map_or_else(|e| e.into_inner().0, |(s, _)| s);
        }
    }
}

impl Approver for WebPlace {
    fn ask(&self, request: &Request, _more: usize) -> Result<Answer, AskError> {
        self.shared.ask(request)
    }

    /// A click, from a paired tab only. The page never gives a touch: a passkey vouches for a tab, it opens no lock.
    fn strongest(&self) -> Needs {
        Needs::Click
    }

    fn present(&self) -> bool {
        self.shared.present()
    }
}
