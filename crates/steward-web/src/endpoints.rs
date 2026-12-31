//! The pairing endpoints (D151, D152). They know nothing of HTTP: `serve.rs` hands them the link the guard found, the
//! origin it is bound to, and the body; they hand back a status or a JSON body.

use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use steward_wire::{
    NewPasskey, Pair, PairChallenge, PairStart, PairState, PasskeyChallenge, PasskeyCode, VERSION,
};

use crate::{
    LinkKey, Shared,
    pair::{self, Assertion, CHALLENGE_SECONDS},
};

/// How long after the person's yes at the Mac the code they type into the page may still come (D154).
pub const CODE_SECONDS: u64 = 60;

pub(crate) enum Reply {
    Code(u16),
    Json(Vec<u8>),
}

fn json(value: &impl serde::Serialize) -> Reply {
    serde_json::to_vec(value).map_or(Reply::Code(500), Reply::Json)
}

impl Shared {
    fn with_link<T>(&self, key: &[u8; 32], f: impl FnOnce(&mut LinkKey) -> T) -> Option<T> {
        self.lock().links.iter_mut().find(|l| l.key == *key).map(f)
    }

    /// `POST /v1/passkey/start`: a challenge for making a passkey, for this link only.
    pub(crate) fn passkey_start(&self, link: &[u8; 32]) -> Reply {
        let (Some(challenge), Some(user)) = (self.random::<32>(), self.random::<16>()) else {
            return Reply::Code(503);
        };
        let until = self.now() + CHALLENGE_SECONDS;
        if self
            .with_link(link, |l| l.passkey_challenge = Some((challenge, until)))
            .is_none()
        {
            return Reply::Code(403);
        }
        json(&PasskeyChallenge {
            challenge: B64URL.encode(challenge),
            rp_id: self.reach.site.to_owned(),
            user_id: B64URL.encode(user),
        })
    }

    /// `POST /v1/passkey`: the passkey a tab made, added only after the person said yes at the Mac (D149).
    pub(crate) fn new_passkey(&self, link: &[u8; 32], origin: &str, new: &NewPasskey) -> Reply {
        if new.v != VERSION {
            return Reply::Code(400);
        }
        let now = self.now();
        // Taken out first: a challenge counts once, whatever comes of it. A code left from an earlier try goes with it:
        // the Mac shows this try's code only after this.
        let challenge = self
            .with_link(link, |l| {
                l.typed_code = None;
                l.passkey_challenge.take()
            })
            .flatten();
        let Some((challenge, _)) = challenge.filter(|(_, until)| now <= *until) else {
            return Reply::Code(403);
        };
        let holds = pair::b64(&new.client_data)
            .is_some_and(|c| pair::client_data_holds(&c, "webauthn.create", &challenge, origin))
            && pair::b64(&new.public_key)
                .and_then(|k| pair::passkey_key(&k))
                .is_some()
            && pair::b64(&new.cred_id).is_some_and(|id| !id.is_empty());
        if !holds {
            return Reply::Code(403);
        }
        let made = format!("{} on {origin}", pair::plain_time(now));
        // Read after the person's touch: the code they typed into this link's page while the Mac showed it, or typed
        // within [`CODE_SECONDS`] after their yes, as the order is theirs. The code is new for each question, so one
        // typed earlier never matches, and the first one that comes is spent by this check, right or wrong.
        let typed = |shown: &str| match self.typed_code(link) {
            Some((id, t)) => id == new.cred_id && t == plain_code(shown),
            None => false,
        };
        match self
            .passkeys
            .add(&new.cred_id, &new.public_key, &made, &typed)
        {
            Ok(()) => {
                self.passkeys_changed();
                Reply::Code(204)
            }
            Err(_) => Reply::Code(403),
        }
    }

    /// `POST /v1/passkey/code`: what the person typed, kept for this link until its passkey's question ends.
    pub(crate) fn passkey_code(&self, link: &[u8; 32], typed: &PasskeyCode) -> Reply {
        if typed.v != VERSION || typed.code.len() > 32 || pair::b64(&typed.cred_id).is_none() {
            return Reply::Code(400);
        }
        let code = (typed.cred_id.clone(), plain_code(&typed.code));
        match self.with_link(link, |l| l.typed_code = Some(code)) {
            Some(()) => {
                self.changed.notify_all();
                Reply::Code(204)
            }
            None => Reply::Code(403),
        }
    }

    /// The code typed on this link's page, taken: the one there, or the first to come within [`CODE_SECONDS`]. Real
    /// time bounds the wait too, in case the clock stands still.
    fn typed_code(&self, link: &[u8; 32]) -> Option<(String, String)> {
        let (started, since) = (Instant::now(), self.now());
        let mut state = self.lock();
        loop {
            let l = state.links.iter_mut().find(|l| l.key == *link)?;
            if let Some(code) = l.typed_code.take() {
                return Some(code);
            }
            if self.now().saturating_sub(since) > CODE_SECONDS
                || started.elapsed() > Duration::from_secs(CODE_SECONDS)
            {
                return None;
            }
            state = self
                .changed
                .wait_timeout(state, crate::TICK)
                .map_or_else(|e| e.into_inner().0, |(s, _)| s);
        }
    }

    /// `POST /v1/pair/start`: a challenge bound to the tab's own key, for this link only.
    pub(crate) fn pair_start(&self, link: &[u8; 32], start: &PairStart) -> Reply {
        if start.v != VERSION {
            return Reply::Code(400);
        }
        let Some(raw) = pair::b64(&start.tab_key) else {
            return Reply::Code(400);
        };
        let Some(tab) = pair::tab_key(&raw) else {
            return Reply::Code(400);
        };
        let Some(fresh) = self.random::<16>() else {
            return Reply::Code(503);
        };
        let challenge = pair::pair_challenge(&raw, &fresh);
        let until = self.now() + CHALLENGE_SECONDS;
        // A new tab key on this link is a reloaded or another tab: the old tab's pairing ends, so the page is not
        // counted as watched by a paired tab that cannot say yes (D158). Whoever can start a pairing could say no.
        if self
            .with_link(link, |l| {
                l.pair_challenge = Some((challenge, tab, until));
                l.tab = None;
                l.paired_by = None;
            })
            .is_none()
        {
            return Reply::Code(403);
        }
        let cred_ids = self
            .passkeys
            .list()
            .iter()
            .map(|k| B64URL.encode(&k.id))
            .collect();
        json(&PairChallenge {
            challenge: B64URL.encode(challenge),
            rp_id: self.reach.site.to_owned(),
            cred_ids,
        })
    }

    /// `POST /v1/pair`: a passkey's assertion over the pairing challenge. It pairs this link with the tab key the
    /// challenge was made of.
    pub(crate) fn pair(&self, link: &[u8; 32], origin: &str, pair: &Pair) -> Reply {
        if pair.v != VERSION {
            return Reply::Code(400);
        }
        let now = self.now();
        let pending = self.with_link(link, |l| l.pair_challenge.take()).flatten();
        let Some((challenge, tab, _)) = pending.filter(|(_, _, until)| now <= *until) else {
            return Reply::Code(403);
        };
        let parts = (
            pair::b64(&pair.cred_id),
            pair::b64(&pair.authenticator_data),
            pair::b64(&pair.client_data),
            pair::b64(&pair.signature),
        );
        let (Some(id), Some(auth), Some(client), Some(sig)) = parts else {
            return Reply::Code(403);
        };
        let Some(key) = self
            .passkeys
            .list()
            .into_iter()
            .find(|k| k.id == id)
            .and_then(|k| pair::passkey_key(&k.spki))
        else {
            return Reply::Code(403);
        };
        let assertion = Assertion {
            site: self.reach.site,
            origin,
            challenge: &challenge,
            key: &key,
            authenticator_data: &auth,
            client_data: &client,
            signature_der: &sig,
        };
        if !assertion.holds() {
            return Reply::Code(403);
        }
        match self.with_link(link, |l| {
            l.tab = Some(tab);
            l.paired_by = Some(id.clone());
        }) {
            Some(()) => Reply::Code(204),
            None => Reply::Code(403),
        }
    }

    /// `GET /v1/pair/state`.
    pub(crate) fn pair_state(&self, link: &[u8; 32]) -> Reply {
        let paired = self.with_link(link, |l| l.tab.is_some()).unwrap_or(false);
        json(&PairState {
            paired,
            passkeys: self.passkeys.list().len(),
        })
    }
}

/// A code as letters and digits in capitals: the person may type it with or without its dash, in small letters.
fn plain_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}
