//! The only code that talks to the helper, to WebCrypto and to the browser's passkeys. Every path is relative, so the
//! page works at whatever address a forward gives it (D144). The link key comes in the URL fragment, which a browser
//! never sends; this tab keeps it in its session storage, so a reload keeps its link. The tab's own key (D151, D161)
//! lives in memory only: made when the page starts, never extractable, never stored. Zen writes a stored WebCrypto key
//! to its profile in the clear, where any program of the user can read it. A reload is a new tab that pairs again.
//!
//! Any failure here is `None`, and the state layer shows it as a no: nothing is retried with less.

use std::cell::{OnceCell, RefCell};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use futures::{Stream, StreamExt};
use gloo_net::{eventsource::futures::EventSource, http::Request};
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use serde::{Serialize, de::DeserializeOwned};
use steward_wire::{
    Choices, Event, NO_CONTEXT, NewPasskey, PageAnswer, Pair, PairChallenge, PairStart, PairState,
    PasskeyChallenge, PasskeyCode, PasskeyStart, Taken, VERSION, YES_CONTEXT,
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::CryptoKey;

use crate::labels;

thread_local! {
    static TOKEN: OnceCell<Option<String>> = const { OnceCell::new() };
    static TAB: RefCell<Option<TabKey>> = const { RefCell::new(None) };
}

struct TabKey {
    private: CryptoKey,
    public_raw: Vec<u8>,
}

/// Where this tab keeps its link key between reloads.
const LINK_SLOT: &str = "steward-link";

/// Read once, then removed from the address bar and kept in this tab's session storage: a reload finds it there.
pub fn token() -> Option<String> {
    TOKEN.with(|t| {
        t.get_or_init(|| {
            let window = web_sys::window()?;
            let session = window.session_storage().ok().flatten();
            let from_link = window
                .location()
                .hash()
                .ok()
                .and_then(|h| h.strip_prefix("#t=").map(str::to_owned))
                .filter(|t| !t.is_empty());
            let Some(token) = from_link else {
                return session?.get_item(LINK_SLOT).ok().flatten();
            };
            if let (Ok(history), Ok(path)) = (window.history(), window.location().pathname()) {
                let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&path));
            }
            if let Some(session) = session {
                let _ = session.set_item(LINK_SLOT, &token);
            }
            Some(token)
        })
        .clone()
    })
}

pub enum Pushed {
    Event(Event),
    /// A push this page cannot read: it shows nothing of it, and says so.
    Unreadable,
    /// The connection dropped; the browser reconnects by itself and the helper says hello again.
    Lost,
}

fn pushed(data: &str) -> Pushed {
    serde_json::from_str::<Event>(data).map_or(Pushed::Unreadable, Pushed::Event)
}

/// The helper's pushes. `EventSource` cannot send a header, so the key goes in the query of this one request.
pub fn events(token: &str) -> Option<(EventSource, impl Stream<Item = Pushed>)> {
    let mut source = EventSource::new(&format!("/v{VERSION}/events?t={token}")).ok()?;
    let stream = source.subscribe("message").ok()?.map(|item| match item {
        Ok((_, msg)) => msg
            .data()
            .as_string()
            .map_or(Pushed::Unreadable, |d| pushed(&d)),
        Err(_) => Pushed::Lost,
    });
    Some((source, stream))
}

async fn post<T: Serialize>(token: &str, path: &str, body: &T) -> Option<gloo_net::http::Response> {
    Request::post(&format!("/v{VERSION}/{path}"))
        .header("x-steward-token", token)
        .json(body)
        .ok()?
        .send()
        .await
        .ok()
        .filter(gloo_net::http::Response::ok)
}

async fn post_json<T: Serialize, R: DeserializeOwned>(
    token: &str,
    path: &str,
    body: &T,
) -> Option<R> {
    post(token, path, body).await?.json::<R>().await.ok()
}

/// A no needs no proof and carries no choices. A yes carries `sig` from [`sign`] over the same `choices`.
pub async fn answer(
    token: &str,
    id: &str,
    yes: bool,
    words: Option<String>,
    sig: Option<String>,
    choices: Choices,
) -> Option<Taken> {
    let body = PageAnswer {
        v: VERSION,
        id: id.to_owned(),
        yes,
        words,
        sig,
        picks: choices.picks,
        ticks: choices.ticks,
    };
    post_json(token, "answers", &body).await
}

// The tab's key (D151).

fn subtle() -> Option<web_sys::SubtleCrypto> {
    Some(web_sys::window()?.crypto().ok()?.subtle())
}

fn obj(pairs: &[(&str, JsValue)]) -> Object {
    let o = Object::new();
    for (k, v) in pairs {
        let _ = Reflect::set(&o, &(*k).into(), v);
    }
    o
}

fn get(o: &JsValue, k: &str) -> Option<JsValue> {
    Reflect::get(o, &k.into())
        .ok()
        .filter(|v| !v.is_undefined() && !v.is_null())
}

fn bytes_of(v: &JsValue) -> Vec<u8> {
    Uint8Array::new(v).to_vec()
}

fn b64(b: &[u8]) -> String {
    B64URL.encode(b)
}

fn unb64(t: &str) -> Option<Vec<u8>> {
    B64URL.decode(t).ok()
}

/// Makes the tab's P-256 key pair. The private half cannot leave WebCrypto (`extractable: false`); a public key can
/// always be exported. `None` when this browser cannot.
pub async fn make_tab_key() -> Option<()> {
    let subtle = subtle()?;
    let algorithm = obj(&[("name", "ECDSA".into()), ("namedCurve", "P-256".into())]);
    let usages = Array::of1(&"sign".into());
    let pair = JsFuture::from(
        subtle
            .generate_key_with_object(&algorithm, false, &usages)
            .ok()?,
    )
    .await
    .ok()?;
    let private: CryptoKey = get(&pair, "privateKey")?.dyn_into().ok()?;
    let public: CryptoKey = get(&pair, "publicKey")?.dyn_into().ok()?;
    let raw = JsFuture::from(subtle.export_key("raw", &public).ok()?)
        .await
        .ok()?;
    let public_raw = bytes_of(&raw);
    if public_raw.len() != 65 || public_raw.first() != Some(&4) {
        return None;
    }
    TAB.with(|t| {
        *t.borrow_mut() = Some(TabKey {
            private,
            public_raw,
        });
    });
    Some(())
}

/// The 32 bytes a question's `id` names, or `None` when it is not 64 hex digits.
fn hash_of(id: &str) -> Option<[u8; 32]> {
    if id.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(id.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// The bytes a yes signs (`steward_wire::Choices` says which): the context, the 32 bytes of the request hash, and the choices' JSON.
fn yes_message(hash: &[u8; 32], choices: &Choices) -> Option<Vec<u8>> {
    let mut out = YES_CONTEXT.to_vec();
    out.extend_from_slice(hash);
    out.extend(serde_json::to_vec(choices).ok()?);
    Some(out)
}

/// The tab key's signature of words sent with a no, base64url: [`NO_CONTEXT`], the request hash and the words.
pub async fn sign_words(id: &str, words: &str) -> Option<String> {
    let mut message = NO_CONTEXT.to_vec();
    message.extend_from_slice(&hash_of(id)?);
    message.extend_from_slice(words.as_bytes());
    let private = TAB.with(|t| t.borrow().as_ref().map(|k| k.private.clone()))?;
    let algorithm = obj(&[("name", "ECDSA".into()), ("hash", "SHA-256".into())]);
    let promise = subtle()?
        .sign_with_object_and_u8_array(&algorithm, &private, &message)
        .ok()?;
    let sig = bytes_of(&JsFuture::from(promise).await.ok()?);
    (sig.len() == 64).then(|| b64(&sig))
}

/// The tab key's signature of a yes to the question `id` names, with these choices, base64url. ECDSA P-256 with
/// SHA-256 over [`yes_message`]; WebCrypto gives it as IEEE P1363: r‖s, 64 bytes.
pub async fn sign(id: &str, choices: &Choices) -> Option<String> {
    let message = yes_message(&hash_of(id)?, choices)?;
    let private = TAB.with(|t| t.borrow().as_ref().map(|k| k.private.clone()))?;
    let algorithm = obj(&[("name", "ECDSA".into()), ("hash", "SHA-256".into())]);
    let promise = subtle()?
        .sign_with_object_and_u8_array(&algorithm, &private, &message)
        .ok()?;
    let sig = bytes_of(&JsFuture::from(promise).await.ok()?);
    (sig.len() == 64).then(|| b64(&sig))
}

// Passkeys (D152): the browser's WebAuthn API, through plain objects.

fn credentials() -> Option<web_sys::CredentialsContainer> {
    Some(web_sys::window()?.navigator().credentials())
}

fn buf_field(o: &JsValue, k: &str) -> Option<String> {
    Some(b64(&bytes_of(&get(o, k)?)))
}

/// Starts pairing with the tab's public key. The challenge is for this tab key and one assertion.
pub async fn pair_start(token: &str) -> Option<PairChallenge> {
    let tab_key = TAB.with(|t| t.borrow().as_ref().map(|k| b64(&k.public_raw)))?;
    post_json(
        token,
        "pair/start",
        &PairStart {
            v: VERSION,
            tab_key,
        },
    )
    .await
}

fn bytes(b64url: &str) -> Option<JsValue> {
    Some(Uint8Array::from(unb64(b64url)?.as_slice()).into())
}

// The browser asks for a passkey only inside the person's press (Safari is strict about it): `ask_*` is called in the
// click handler itself, with a challenge fetched before, and `send_*` waits for the browser afterwards.

/// Asks the browser for an assertion by one of the helper's passkeys. Call it in the press.
pub fn ask_assertion(start: &PairChallenge) -> Option<Promise> {
    let allow = Array::new();
    for id in &start.cred_ids {
        allow.push(&obj(&[("type", "public-key".into()), ("id", bytes(id)?)]).into());
    }
    let public_key = obj(&[
        ("challenge", bytes(&start.challenge)?),
        ("rpId", start.rp_id.as_str().into()),
        ("allowCredentials", allow.into()),
        ("userVerification", "required".into()),
    ]);
    let options = obj(&[("publicKey", public_key.into())]);
    credentials()?
        .get_with_options(options.unchecked_ref())
        .ok()
}

/// Gives the helper the assertion the browser made. `Some` when the tab is paired.
pub async fn send_assertion(token: &str, asked: Promise) -> Option<()> {
    let cred = JsFuture::from(asked).await.ok()?;
    let response = get(&cred, "response")?;
    let body = Pair {
        v: VERSION,
        cred_id: buf_field(&cred, "rawId")?,
        authenticator_data: buf_field(&response, "authenticatorData")?,
        client_data: buf_field(&response, "clientDataJSON")?,
        signature: buf_field(&response, "signature")?,
    };
    post(token, "pair", &body).await.map(drop)
}

/// A challenge to make a passkey with.
pub async fn passkey_start(token: &str) -> Option<PasskeyChallenge> {
    post_json(token, "passkey/start", &PasskeyStart { v: VERSION }).await
}

/// Asks the browser to make a passkey for the helper's site. Call it in the press.
pub fn ask_passkey(start: &PasskeyChallenge) -> Option<Promise> {
    let es256 = obj(&[("type", "public-key".into()), ("alg", JsValue::from(-7))]);
    let public_key = obj(&[
        (
            "rp",
            obj(&[
                ("id", start.rp_id.as_str().into()),
                ("name", labels::PASSKEY_SITE_NAME.into()),
            ])
            .into(),
        ),
        (
            "user",
            obj(&[
                ("id", bytes(&start.user_id)?),
                ("name", labels::PASSKEY_USER_NAME.into()),
                ("displayName", labels::PASSKEY_DISPLAY_NAME.into()),
            ])
            .into(),
        ),
        ("challenge", bytes(&start.challenge)?),
        ("pubKeyCredParams", Array::of1(&es256).into()),
        (
            "authenticatorSelection",
            obj(&[
                ("residentKey", "required".into()),
                ("userVerification", "required".into()),
            ])
            .into(),
        ),
        ("attestation", "none".into()),
    ]);
    let options = obj(&[("publicKey", public_key.into())]);
    credentials()?
        .create_with_options(options.unchecked_ref())
        .ok()
}

/// Hands the new passkey's public key to the helper. It counts only once the person typed the Mac's code here
/// ([`passkey_code`]) and approved it at the Mac (D154); this waits for that.
pub async fn send_passkey(token: &str, asked: Promise, made: impl Fn(String)) -> Option<()> {
    let cred = JsFuture::from(asked).await.ok()?;
    let response = get(&cred, "response")?;
    let spki = get(&response, "getPublicKey")?
        .dyn_into::<js_sys::Function>()
        .ok()?
        .call0(&response)
        .ok()
        .filter(|v| !v.is_null() && !v.is_undefined())?;
    let spki = bytes_of(&spki);
    let cred_id = buf_field(&cred, "rawId")?;
    made(cred_id.clone());
    let body = NewPasskey {
        v: VERSION,
        cred_id,
        public_key: b64(&spki),
        client_data: buf_field(&response, "clientDataJSON")?,
    };
    post(token, "passkey", &body).await.map(drop)
}

/// The code the Mac window shows, as the person typed it (D154). It is sent while that question waits.
pub async fn passkey_code(token: &str, cred_id: &str, code: &str) -> bool {
    let body = PasskeyCode {
        v: VERSION,
        cred_id: cred_id.to_owned(),
        code: code.to_owned(),
    };
    post(token, "passkey/code", &body).await.is_some()
}

/// Whether this tab's pairing holds, and how many passkeys the helper knows.
pub async fn pair_state(token: &str) -> Option<PairState> {
    Request::get(&format!("/v{VERSION}/pair/state"))
        .header("x-steward-token", token)
        .send()
        .await
        .ok()
        .filter(gloo_net::http::Response::ok)?
        .json()
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_64_hex_digits() {
        let id = "00ff".repeat(16);
        assert_eq!(hash_of(&id).map(|h| h[1]), Some(0xff));
        assert_eq!(hash_of(&id[..62]), None);
        assert_eq!(hash_of(&format!("{}zz", &id[..62])), None);
        assert_eq!(hash_of(&format!("{}é", &id[..62])), None);
    }

    #[test]
    fn a_yes_signs_the_domain_the_hash_and_the_choices() {
        let mut c = Choices::default();
        c.picks.insert("level".into(), "open".into());
        let m = yes_message(&[7; 32], &c).unwrap_or_default();
        let mut want = b"steward-yes/v1\0".to_vec();
        want.extend([7; 32]);
        want.extend(br#"{"picks":{"level":"open"},"ticks":{}}"#);
        assert_eq!(m, want);
    }

    #[test]
    fn a_push_this_page_cannot_read_is_unreadable_not_a_lost_link() {
        assert!(matches!(
            pushed(r#"{"type":"passkeys","v":1,"count":2}"#),
            Pushed::Event(Event::Passkeys { count: 2, .. })
        ));
        assert!(matches!(pushed(r#"{"type":"other"}"#), Pushed::Unreadable));
    }
}
