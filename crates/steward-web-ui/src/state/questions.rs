//! The questions screen's store: signals, and the few decisions the page makes. Only this layer calls `api`.

use std::time::Duration;

use futures::StreamExt;
use leptos::{prelude::*, task::spawn_local};
use steward_wire::{Asked, Choices, Event, Taken};

use crate::{api, choices::Reply, labels};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Connecting,
    Connected,
    Lost,
    NoToken,
}

#[derive(Clone, Copy)]
pub struct QuestionsStore {
    pub open: RwSignal<Vec<Asked>>,
    pub link: RwSignal<Link>,
    pub notice: RwSignal<Option<&'static str>>,
    /// Seconds since the epoch, ticking, for the time left on each question.
    pub now: RwSignal<u64>,
    /// False for a second after the list of questions changed: a card that slid under the pointer, because another
    /// was answered or taken away, must not catch a click meant for the one before (the Mac window waits too).
    pub settled: RwSignal<bool>,
    changes: StoredValue<u32>,
}

/// How long the yes buttons stay off after the list changed.
const SETTLE: Duration = Duration::from_secs(1);

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn now() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

impl QuestionsStore {
    /// `on_passkeys`: the helper's push about passkeys goes to the pairing store.
    pub fn start(on_passkeys: Callback<u32>) -> Self {
        let store = Self {
            open: RwSignal::new(vec![]),
            link: RwSignal::new(Link::Connecting),
            notice: RwSignal::new(None),
            now: RwSignal::new(now()),
            settled: RwSignal::new(false),
            changes: StoredValue::new(0),
        };
        Effect::new(move |_| {
            store.open.track();
            store.settled.set(false);
            let change = store.changes.get_value().wrapping_add(1);
            store.changes.set_value(change);
            set_timeout(
                move || {
                    if store.changes.get_value() == change {
                        store.settled.set(true);
                    }
                },
                SETTLE,
            );
        });
        set_interval(move || store.now.set(now()), Duration::from_secs(1));
        let Some(token) = api::token() else {
            store.link.set(Link::NoToken);
            return store;
        };
        spawn_local(async move {
            let Some((_source, mut pushed)) = api::events(&token) else {
                store.link.set(Link::Lost);
                return;
            };
            while let Some(p) = pushed.next().await {
                match p {
                    api::Pushed::Event(Event::Hello { questions, .. }) => {
                        store.open.set(questions);
                        store.link.set(Link::Connected);
                    }
                    api::Pushed::Event(Event::Asked { question, .. }) => {
                        store.open.update(|o| {
                            if !o.iter().any(|q| q.id == question.id) {
                                o.push(question);
                            }
                        });
                    }
                    api::Pushed::Event(Event::Gone { id, .. }) => {
                        store.open.update(|o| o.retain(|q| q.id != id));
                    }
                    api::Pushed::Event(Event::Passkeys { count, .. }) => on_passkeys.run(count),
                    api::Pushed::Unreadable => store.notice.set(Some(labels::UNREADABLE)),
                    api::Pushed::Lost => store.link.set(Link::Lost),
                }
            }
        });
        store
    }

    pub fn left(&self, expires: u64) -> Signal<u64> {
        let now = self.now;
        Signal::derive(move || expires.saturating_sub(now.get()))
    }

    /// `(id, reply)`. A yes goes out only from a paired tab, signed by its key, with what the person filled in. A no
    /// carries neither.
    pub fn answer(&self, paired: Signal<bool>) -> Callback<(String, Reply)> {
        let store = *self;
        Callback::new(move |(id, reply): (String, Reply)| {
            let Some(token) = api::token() else { return };
            store.notice.set(None);
            if reply.yes && !paired.get_untracked() {
                store.notice.set(Some(labels::PAIR_FIRST));
                return;
            }
            spawn_local(async move {
                // A yes signs the very choices it sends; a no sends none.
                let (sig, choices) = if reply.yes {
                    let Some(sig) = api::sign(&id, &reply.choices).await else {
                        store.notice.set(Some(labels::SIGN_FAILED));
                        return;
                    };
                    (Some(sig), reply.choices)
                } else {
                    // Words count only when this paired tab signs them; without a pairing they are dropped.
                    let sig = match reply.words.as_deref() {
                        Some(w) if !w.trim().is_empty() => api::sign_words(&id, w).await,
                        _ => None,
                    };
                    (sig, Choices::default())
                };
                // Gone from the page at once; the helper's own "gone" event confirms it.
                store.open.update(|o| o.retain(|q| q.id != id));
                let notice =
                    match api::answer(&token, &id, reply.yes, reply.words, sig, choices).await {
                        Some(Taken::Taken) => None,
                        Some(Taken::Unknown) => Some(labels::TAKEN_UNKNOWN),
                        Some(Taken::TooWeak) => Some(labels::TAKEN_WEAK),
                        None => Some(labels::FAILED),
                    };
                store.notice.set(notice);
            });
        })
    }
}
