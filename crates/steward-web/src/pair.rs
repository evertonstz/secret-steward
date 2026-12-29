//! Pairing a tab with a passkey (D151, D152), and checking the yeses of a paired tab.
//!
//! The link reaches the page, but not only the person can get it: any program of the user, Claude's Bash included, can
//! call the helper, ask for a link and post a yes with it. A click over a wire is worth nothing by itself (`remote.rs`
//! says the same of another device). So a tab makes a key pair of its own, and a passkey the person added at the Mac
//! (D149) vouches for that key once: the passkey signs a challenge made of the tab's public key. From then on a yes
//! counts only with a signature by that tab key over the request's hash. A program that only has the link has neither
//! the passkey nor the tab's private key.
//!
//! The WebAuthn checks are the few a passkey assertion needs, written out (as the prototype did): `webauthn-rs` and
//! `passkey-rs` were not added, as both bring an attestation and a credential-state model this page does not use, and
//! a much larger tree beside open secrets. The signatures are checked by `p256`.

use std::fmt::Debug;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use p256::{
    ecdsa::{Signature, VerifyingKey, signature::Verifier as _},
    pkcs8::DecodePublicKey as _,
};
use sha2::{Digest, Sha256};
use steward_wire::{Choices, NO_CONTEXT, YES_CONTEXT};

/// A passkey that may pair a tab, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasskeyKey {
    pub id: Vec<u8>,
    /// SubjectPublicKeyInfo, DER.
    pub spki: Vec<u8>,
}

/// The page's passkeys. The program implements it over the service.
pub trait Passkeys: Send + Sync + Debug {
    fn list(&self) -> Vec<PasskeyKey>;
    /// Adds one, after the person said yes at the Mac (D149); blocks while they are asked. `typed` says whether the page
    /// that sent it typed the code the Mac showed (D154). `Err`: not added.
    fn add(
        &self,
        id: &str,
        public_key: &str,
        made: &str,
        typed: &dyn Fn(&str) -> bool,
    ) -> Result<(), String>;
}

/// A challenge lives this long, and is used once.
pub(crate) const CHALLENGE_SECONDS: u64 = 120;
/// User present and user verified, in the flags byte of the authenticator data.
const UP_UV: u8 = 0x01 | 0x04;

pub(crate) fn b64(text: &str) -> Option<Vec<u8>> {
    B64URL.decode(text).ok()
}

/// What the browser says it signed for: the ceremony, our challenge and the page's own origin.
pub(crate) fn client_data_holds(bytes: &[u8], kind: &str, challenge: &[u8], origin: &str) -> bool {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    v["type"] == kind
        && v["challenge"].as_str().and_then(b64).as_deref() == Some(challenge)
        && v["origin"].as_str() == Some(origin)
        // Signed inside a frame of another site: never ours.
        && v["crossOrigin"].as_bool() != Some(true)
}

/// A key the page can verify: P-256, as SubjectPublicKeyInfo.
pub(crate) fn passkey_key(spki: &[u8]) -> Option<VerifyingKey> {
    VerifyingKey::from_public_key_der(spki).ok()
}

/// A tab's key: the raw uncompressed P-256 point, 65 bytes.
pub(crate) fn tab_key(raw: &[u8]) -> Option<VerifyingKey> {
    (raw.len() == 65 && raw[0] == 0x04)
        .then(|| VerifyingKey::from_sec1_bytes(raw).ok())
        .flatten()
}

/// The challenge a passkey signs to vouch for a tab key: bound to that key, and fresh.
pub(crate) fn pair_challenge(tab_key: &[u8], fresh: &[u8; 16]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"steward-pair\0");
    h.update(tab_key);
    h.update(fresh);
    h.finalize().into()
}

/// What a passkey assertion must hold to pair a tab.
pub(crate) struct Assertion<'a> {
    pub(crate) site: &'a str,
    pub(crate) origin: &'a str,
    pub(crate) challenge: &'a [u8],
    pub(crate) key: &'a VerifyingKey,
    pub(crate) authenticator_data: &'a [u8],
    pub(crate) client_data: &'a [u8],
    pub(crate) signature_der: &'a [u8],
}

impl Assertion<'_> {
    /// The site's hash, the person present and verified, the challenge and origin, and the passkey's signature over
    /// the authenticator data and the hash of the client data.
    pub(crate) fn holds(&self) -> bool {
        let auth = self.authenticator_data;
        if auth.len() < 37
            || auth[..32] != Sha256::digest(self.site.as_bytes())[..]
            || auth[32] & UP_UV != UP_UV
        {
            return false;
        }
        if !client_data_holds(
            self.client_data,
            "webauthn.get",
            self.challenge,
            self.origin,
        ) {
            return false;
        }
        let Ok(sig) = Signature::from_der(self.signature_der) else {
            return false;
        };
        let mut signed = auth.to_vec();
        signed.extend_from_slice(&Sha256::digest(self.client_data));
        self.key.verify(&signed, &sig).is_ok()
    }
}

/// What a tab signs for a yes: [`YES_CONTEXT`], the request hash, and the choices as JSON (see [`Choices`]). The
/// choices are signed too: the transport is never trusted, and a pick changed on the way would change what happens.
pub fn signed_yes(request: &[u8; 32], choices: &Choices) -> Option<Vec<u8>> {
    let mut out = YES_CONTEXT.to_vec();
    out.extend_from_slice(request);
    out.extend(serde_json::to_vec(choices).ok()?);
    Some(out)
}

/// A yes of a paired tab: its key's signature, `r || s`, over [`signed_yes`] of what it sent.
pub(crate) fn yes_holds(
    tab: &VerifyingKey,
    request: &[u8; 32],
    choices: &Choices,
    sig: Option<&str>,
) -> bool {
    let (Some(sig), Some(signed)) = (sig.and_then(b64), signed_yes(request, choices)) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&sig) else {
        return false;
    };
    tab.verify(&signed, &sig).is_ok()
}

/// Words with a no, from a paired tab: its key's signature, `r || s`, over [`NO_CONTEXT`], the request hash and the words.
pub(crate) fn words_hold(
    tab: &VerifyingKey,
    request: &[u8; 32],
    words: &str,
    sig: Option<&str>,
) -> bool {
    let Some(sig) = sig.and_then(b64) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&sig) else {
        return false;
    };
    let mut signed = NO_CONTEXT.to_vec();
    signed.extend_from_slice(request);
    signed.extend_from_slice(words.as_bytes());
    tab.verify(&signed, &sig).is_ok()
}

/// "2026-12-29 14:03 UTC". The date from days since 1970 is H. Hinnant's `civil_from_days`; `time` or `chrono` would
/// be a new dependency for this one line of text.
pub(crate) fn plain_time(seconds: u64) -> String {
    let days = seconds / 86_400;
    let (hour, minute) = ((seconds % 86_400) / 3600, (seconds % 3600) / 60);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

#[cfg(test)]
mod tests {
    use super::plain_time;

    #[test]
    fn times_read_as_dates() {
        assert_eq!(plain_time(0), "1970-01-01 00:00 UTC");
        assert_eq!(plain_time(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(plain_time(1_798_552_980), "2026-12-29 14:03 UTC");
    }
}
