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
    let fill = |out: &mut [u8]| {
        random
            .fill(out)
            .map_err(|_| Fail::internal("No random bytes are available."))
    };
    let mut key = vec![0; 32];
    fill(&mut key)?;
    let key = Secret::new(key);
    let mut sealed = vec![0; NONCE];
    fill(&mut sealed)?;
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

/// Opens a secret that has no prompt.
pub fn open_unprotected(name: &str, sealed: &SealedValue) -> Result<Secret, Fail> {
    let key = sealed
        .open_key
        .as_deref()
        .ok_or_else(|| Fail::internal("This secret needs an approval."))?;
    with_key(name, sealed, &Secret::new(decode(key)?))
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
    let lock = locks
        .iter()
        .find(|l| l.id() == id)
        .ok_or_else(|| Fail::internal(format!("There is no lock named {id}.")))?;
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
