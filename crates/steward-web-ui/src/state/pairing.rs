//! Pairing this tab (D151, D152). The tab makes its key when the page starts; a passkey the helper knows vouches for
//! it once; from then on the tab signs each yes. Until then the page can say no and nothing more. Whether the tab is
//! paired is what this tab saw: the helper said 204 to its own pairing. A reload makes a new key and a new tab.
//!
//! The browser asks for a passkey only inside the person's press, so every challenge is fetched before the button is
//! shown, and one that is too old is fetched again with one more press asked for.

use std::time::Duration;

use leptos::{prelude::*, task::spawn_local};
use steward_wire::{PairChallenge, PasskeyChallenge};

use crate::{api, labels};

/// The helper keeps a challenge two minutes. Less here: the press, the browser and the network take time too.
const CHALLENGE_MS: f64 = 100_000.0;
/// How long the page waits for the helper's push about a new passkey before it starts to ask itself.
const PUSH_WAIT: Duration = Duration::from_secs(10);
/// How often it then asks.
const POLL: Duration = Duration::from_secs(2);
/// How many times: about as long as the Mac window waits for an answer.
const POLLS_MAX: u32 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pair {
    /// Making the tab's key, or asking the helper for a challenge.
    Checking,
    /// This browser could not make the key: the tab can only say no.
    NoKey,
    /// The helper could not be asked: try again.
    Failed,
    /// A passkey can pair the tab.
    Ready,
    /// The browser asks for the passkey.
    Pairing,
    Paired,
    /// The helper knows no passkey yet.
    NoPasskey,
    /// The browser makes a passkey.
    Adding,
    /// The helper asks the person at the Mac to approve the new passkey.
    Approve,
}

/// A challenge and when it came, by the page's clock.
type Fresh<T> = Option<(T, f64)>;

#[derive(Clone, Copy)]
pub struct PairStore {
    pub pair: RwSignal<Pair>,
    pub problem: RwSignal<Option<&'static str>>,
    /// The code the person typed from the Mac, while its question waits (D154).
    pub code: RwSignal<String>,
    pub code_sent: RwSignal<bool>,
    /// The passkey this tab made, which the typed code is for.
    made: RwSignal<Option<String>>,
    pair_challenge: StoredValue<Fresh<PairChallenge>>,
    passkey_challenge: StoredValue<Fresh<PasskeyChallenge>>,
    /// Counts the helper's pushes about passkeys, and the last count, so a wait can tell it heard one.
    heard: StoredValue<(u32, u32)>,
}

fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// The value, when it is still young enough to use.
fn fresh<T>(taken: Fresh<T>) -> Option<T> {
    taken
        .filter(|(_, at)| now_ms() - at < CHALLENGE_MS)
        .map(|(v, _)| v)
}

impl PairStore {
    pub fn start() -> Self {
        let store = Self {
            pair: RwSignal::new(Pair::Checking),
            problem: RwSignal::new(None),
            code: RwSignal::new(String::new()),
            code_sent: RwSignal::new(false),
            made: RwSignal::new(None),
            pair_challenge: StoredValue::new(None),
            passkey_challenge: StoredValue::new(None),
            heard: StoredValue::new((0, 0)),
        };
        if api::token().is_none() {
            store.pair.set(Pair::NoKey);
            return store;
        }
        spawn_local(async move {
            if api::make_tab_key().await.is_none() {
                store.pair.set(Pair::NoKey);
                return;
            }
            store.refresh().await;
        });
        store
    }

    pub fn paired(&self) -> Signal<bool> {
        let pair = self.pair;
        Signal::derive(move || pair.get() == Pair::Paired)
    }

    /// Fresh challenges for this tab key: one to pair with, and one to make a passkey with when the helper knows none.
    async fn refresh(self) {
        let Some(token) = api::token() else { return };
        self.pair.set(Pair::Checking);
        let Some(c) = api::pair_start(&token).await else {
            self.pair.set(Pair::Failed);
            return;
        };
        if !c.cred_ids.is_empty() {
            self.pair_challenge.set_value(Some((c, now_ms())));
            self.pair.set(Pair::Ready);
            return;
        }
        let Some(p) = api::passkey_start(&token).await else {
            self.pair.set(Pair::Failed);
            return;
        };
        self.passkey_challenge.set_value(Some((p, now_ms())));
        self.pair.set(Pair::NoPasskey);
    }

    /// What the one button of the pairing panel does in the state it is in. Runs inside the press.
    pub fn press(&self) -> Callback<()> {
        let store = *self;
        Callback::new(move |()| {
            store.problem.set(None);
            match store.pair.get_untracked() {
                Pair::Ready => store.pair_now(),
                Pair::NoPasskey => store.add_passkey(),
                Pair::Failed => spawn_local(store.refresh()),
                _ => {}
            }
        })
    }

    /// One press was not enough: the challenge was too old. A new one, and the person presses again.
    fn stale(self) {
        self.problem.set(Some(labels::CHALLENGE_STALE));
        spawn_local(self.refresh());
    }

    fn pair_now(self) {
        let Some(token) = api::token() else { return };
        let Some(challenge) = fresh(self.pair_challenge.try_update_value(Option::take).flatten())
        else {
            return self.stale();
        };
        // In the press itself.
        let Some(asked) = api::ask_assertion(&challenge) else {
            self.problem.set(Some(labels::PAIR_FAILED));
            return spawn_local(self.refresh());
        };
        self.pair.set(Pair::Pairing);
        spawn_local(async move {
            if api::send_assertion(&token, asked).await.is_some() {
                self.pair.set(Pair::Paired);
            } else {
                self.problem.set(Some(labels::PAIR_FAILED));
                self.refresh().await;
            }
        });
    }

    /// Sends what the person typed from the Mac.
    pub fn send_code(self) -> Callback<()> {
        Callback::new(move |()| {
            let Some(token) = api::token() else { return };
            let typed = self.code.get_untracked();
            let Some(id) = self.made.get_untracked() else {
                return;
            };
            spawn_local(async move {
                let sent = api::passkey_code(&token, &id, &typed).await;
                self.code_sent.set(sent);
                if !sent {
                    self.problem.set(Some(labels::PASSKEY_FAILED));
                }
            });
        })
    }

    fn add_passkey(self) {
        let Some(token) = api::token() else { return };
        let Some(challenge) = fresh(
            self.passkey_challenge
                .try_update_value(Option::take)
                .flatten(),
        ) else {
            return self.stale();
        };
        // In the press itself.
        let Some(asked) = api::ask_passkey(&challenge) else {
            self.problem.set(Some(labels::PASSKEY_FAILED));
            return spawn_local(self.refresh());
        };
        self.pair.set(Pair::Adding);
        let before = self.heard.get_value().0;
        spawn_local(async move {
            let (code, sent, made) = (self.code, self.code_sent, self.made);
            if api::send_passkey(&token, asked, move |id| {
                code.set(String::new());
                sent.set(false);
                made.set(Some(id));
            })
            .await
            .is_none()
            {
                self.code.set(String::new());
                self.problem.set(Some(labels::PASSKEY_FAILED));
                self.refresh().await;
                return;
            }
            // The person may have approved it already, while the browser was still busy.
            let (heard, count) = self.heard.get_value();
            if heard != before && count > 0 {
                self.refresh().await;
                return;
            }
            self.pair.set(Pair::Approve);
            self.wait_for_approval(&token).await;
        });
    }

    /// The helper pushes the new count; without a push for a while, the page asks itself.
    async fn wait_for_approval(self, token: &str) {
        let before = self.heard.get_value().0;
        gloo_timers::future::sleep(PUSH_WAIT).await;
        for _ in 0..POLLS_MAX {
            if self.pair.get_untracked() != Pair::Approve || self.heard.get_value().0 != before {
                return;
            }
            if api::pair_state(token).await.is_some_and(|s| s.passkeys > 0) {
                self.refresh().await;
                return;
            }
            gloo_timers::future::sleep(POLL).await;
        }
        if self.pair.get_untracked() == Pair::Approve {
            self.problem.set(Some(labels::PASSKEY_FAILED));
            self.refresh().await;
        }
    }

    /// The helper's push: the number of passkeys changed.
    pub fn on_passkeys(&self) -> Callback<u32> {
        let store = *self;
        Callback::new(move |count: u32| {
            store.heard.update_value(|(n, c)| {
                *n += 1;
                *c = count;
            });
            match store.pair.get_untracked() {
                Pair::Approve if count > 0 => spawn_local(store.refresh()),
                Pair::Ready | Pair::NoPasskey | Pair::Failed => spawn_local(store.refresh()),
                // A passkey went: the helper may have dropped this tab's pairing with it.
                Pair::Paired => spawn_local(async move {
                    let Some(token) = api::token() else { return };
                    if api::pair_state(&token).await.is_some_and(|s| !s.paired) {
                        store.problem.set(Some(labels::UNPAIRED));
                        store.refresh().await;
                    }
                }),
                _ => {}
            }
        })
    }
}
