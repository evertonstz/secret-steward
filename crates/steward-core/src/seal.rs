//! One random key per secret, and that key sealed once per lock (D52).

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};

use crate::{
    Fail, Secret,
    approval::Approval,
    model::{Level, LockedKey, SealedValue},
    plug::{Lock, Random},
};

const NONCE: usize = 24;

fn cipher(key: &Secret) -> Result<XChaCha20Poly1305, Fail> {
    XChaCha20Poly1305::new_from_slice(key.expose())
        .map_err(|_| Fail::internal("The secret's key is damaged."))
}

fn fresh(random: &dyn Random, count: usize) -> Result<Vec<u8>, Fail> {
    let mut out = vec![0; count];
    random
        .fill(&mut out)
        .map_err(|_| Fail::internal("No random bytes are available."))?;
    Ok(out)
}

fn new_key(random: &dyn Random) -> Result<Secret, Fail> {
    fresh(random, 32).map(Secret::new)
}

/// Seals `value` under a new key. The name is bound in, so a sealed value cannot be moved to another secret.
pub fn seal(
    name: &str,
    value: &Secret,
    level: Level,
    locks: &[&dyn Lock],
    random: &dyn Random,
) -> Result<SealedValue, Fail> {
    if level != Level::Open && locks.is_empty() {
        return Err(Fail::internal("A protected secret needs a lock."));
    }
    let key = new_key(random)?;
    let mut sealed = fresh(random, NONCE)?;
    let nonce = XNonce::try_from(sealed.as_slice())
        .map_err(|_| Fail::internal("The value could not be sealed."))?;
    let body = cipher(&key)?
        .encrypt(
            &nonce,
            Payload {
                msg: value.expose(),
                aad: name.as_bytes(),
            },
        )
        .map_err(|_| Fail::internal("The value could not be sealed."))?;
    sealed.extend(body);
    let locked_keys = locks
        .iter()
        .map(|l| {
            Ok(LockedKey {
                lock: l.id().to_owned(),
                sealed: B64.encode(l.seal(&key).map_err(|e| {
                    Fail::internal(format!("The lock could not seal the key: {e}."))
                })?),
            })
        })
        .collect::<Result<_, Fail>>()?;
    Ok(SealedValue {
        value: B64.encode(sealed),
        open_key: (level == Level::Open).then(|| B64.encode(key.expose())),
        locked_keys,
    })
}

fn decode(text: &str) -> Result<Vec<u8>, Fail> {
    B64.decode(text)
        .map_err(|_| Fail::internal("The stored secret is damaged."))
}

fn with_key(name: &str, sealed: &SealedValue, key: &Secret) -> Result<Secret, Fail> {
    let bytes = decode(&sealed.value)?;
    let (nonce, body) = bytes
        .split_at_checked(NONCE)
        .ok_or_else(|| Fail::internal("The stored secret is damaged."))?;
    cipher(key)?
        .decrypt(
            &XNonce::try_from(nonce)
                .map_err(|_| Fail::internal("The stored secret is damaged."))?,
            Payload {
                msg: body,
                aad: name.as_bytes(),
            },
        )
        .map(Secret::new)
        .map_err(|_| Fail::internal("The stored secret could not be opened."))
}

/// A key as text, for what is sealed outside the store.
pub fn new_text_key(random: &dyn Random) -> Result<String, Fail> {
    new_key(random).map(|k| B64.encode(k.expose()))
}

/// Seals bytes that are no secret's value.
pub fn seal_bytes(key: &str, bytes: &[u8], random: &dyn Random) -> Result<Vec<u8>, Fail> {
    let failed = || Fail::internal("The text could not be sealed.");
    let mut sealed = fresh(random, NONCE)?;
    let nonce = XNonce::try_from(sealed.as_slice()).map_err(|_| failed())?;
    let body = cipher(&Secret::new(decode(key)?))?
        .encrypt(&nonce, bytes)
        .map_err(|_| failed())?;
    sealed.extend(body);
    Ok(sealed)
}

pub fn open_bytes(key: &str, sealed: &[u8]) -> Result<Secret, Fail> {
    let failed = || Fail::internal("The sealed text is damaged.");
    let (nonce, body) = sealed.split_at_checked(NONCE).ok_or_else(failed)?;
    cipher(&Secret::new(decode(key)?))?
        .decrypt(&XNonce::try_from(nonce).map_err(|_| failed())?, body)
        .map(Secret::new)
        .map_err(|_| failed())
}

/// Opens a secret that has no prompt.
pub fn open_unprotected(name: &str, sealed: &SealedValue) -> Result<Secret, Fail> {
    let key = sealed
        .open_key
        .as_deref()
        .ok_or_else(|| Fail::internal("This secret needs an approval."))?;
    with_key(name, sealed, &Secret::new(decode(key)?))
}

/// Uses an approval up for a change that opens no value. The lock must open a fresh key with it: an answer alone, which a
/// transport could forge, proves nothing. Needs no stored key, so a secret whose own key is lost can still be removed.
///
/// `own`: the locks of the secret. Another lock's yes does not count for it.
pub fn prove(
    name: &str,
    own: &[String],
    locks: &[&dyn Lock],
    random: &dyn Random,
    approval: Approval,
) -> Result<(), Fail> {
    if approval.secret() != name {
        return Err(Fail::internal("The approval is for another secret."));
    }
    let id = approval.lock().to_owned();
    if !own.contains(&id) {
        return Err(Fail::internal(format!("This secret has no {id} lock.")));
    }
    let lock = named(locks, &id)?;
    let key = new_key(random)?;
    let opened = lock
        .seal(&key)
        .and_then(|sealed| lock.open(&sealed, approval))
        .map_err(|e| Fail::internal(format!("The lock did not open: {e}.")))?;
    if opened.expose() != key.expose() {
        return Err(Fail::internal("The lock opened something else."));
    }
    Ok(())
}

fn named<'a>(locks: &[&'a dyn Lock], id: &str) -> Result<&'a dyn Lock, Fail> {
    locks
        .iter()
        .find(|l| l.id() == id)
        .copied()
        .ok_or_else(|| Fail::internal(format!("There is no lock named {id}.")))
}

/// Opens a protected secret with the lock the approval is for.
pub fn open_locked(
    name: &str,
    sealed: &SealedValue,
    locks: &[&dyn Lock],
    approval: Approval,
) -> Result<Secret, Fail> {
    if approval.secret() != name {
        return Err(Fail::internal("The approval is for another secret."));
    }
    let id = approval.lock().to_owned();
    let lock = named(locks, &id)?;
    let copy = sealed
        .locked_keys
        .iter()
        .find(|k| k.lock == id)
        .ok_or_else(|| Fail::internal(format!("This secret has no {id} lock.")))?;
    let key = lock
        .open(&decode(&copy.sealed)?, approval)
        .map_err(|e| Fail::internal(format!("The lock did not open: {e}.")))?;
    with_key(name, sealed, &key)
}
