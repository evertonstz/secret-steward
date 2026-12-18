//! The user's own signing key, made again from a passphrase each time and never kept (D37).

use std::str::FromStr as _;

use anyhow::{Context as _, Result, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use p256::{
    SecretKey,
    ecdsa::{DerSignature, SigningKey},
    elliptic_curve::sec1::ToSec1Point as _,
    pkcs8::LineEnding,
};
use sha2::{Digest as _, Sha256};
use x509_cert::{
    TbsCertificate,
    builder::{self, Builder as _, CertificateBuilder, profile::BuilderProfile},
    der::{Encode as _, EncodePem as _, asn1::UtcTime, oid::ObjectIdentifier},
    ext::{
        Extension, ToExtension as _,
        pkix::{ExtendedKeyUsage, KeyUsage, KeyUsages},
    },
    name::Name,
    serial_number::SerialNumber,
    spki::{SubjectPublicKeyInfo, SubjectPublicKeyInfoRef},
    time::{Time, Validity},
};
use zeroize::Zeroizing;

/// Guessing is possible for whoever has the public certificate, so a short passphrase is refused.
pub const PASSPHRASE_MIN: usize = 16;
/// 256 MiB and 4 passes: about a second here, and as much for every guess. Never change these: other numbers, another key.
const MEMORY_KIB: u32 = 256 * 1024;
const PASSES: u32 = 4;
const CONTEXT: &[u8] = b"secret-steward/signing/v1/";
const CODE_SIGNING: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.5.5.7.3.3");
const P256: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.10045.3.1.7");
// Fixed dates: the certificate must come out the same, byte for byte, every time.
const FROM: u64 = 1_735_689_600;
const UNTIL: u64 = 2_500_000_000;

pub struct Identity {
    pub certificate_pem: String,
    /// SEC1, the form `security import` reads for this kind of key.
    pub key_pem: Zeroizing<String>,
    pub certificate_der: Vec<u8>,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity")
    }
}

impl Identity {
    /// Says whether two passphrases were the same, without keeping either.
    pub fn fingerprint(&self) -> String {
        Sha256::digest(&self.certificate_der)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

pub fn identity(passphrase: &str, salt: &[u8]) -> Result<Identity> {
    ensure!(
        passphrase.chars().count() >= PASSPHRASE_MIN,
        "the passphrase needs at least {PASSPHRASE_MIN} characters"
    );
    let params =
        Params::new(MEMORY_KIB, PASSES, 1, Some(32)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut seed = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(
            passphrase.as_bytes(),
            &[CONTEXT, salt].concat(),
            seed.as_mut(),
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let key = SecretKey::from_slice(seed.as_ref())
        .context("this passphrase gives no valid key; choose another")?;
    let signer = SigningKey::from(&key);
    let time =
        |s| UtcTime::from_unix_duration(std::time::Duration::from_secs(s)).map(Time::UtcTime);
    let validity = Validity::new(time(FROM)?, time(UNTIL)?);
    let public = SubjectPublicKeyInfo::from_key(signer.verifying_key())?;
    let profile = SelfSigned(Name::from_str("CN=secret-steward local signing")?);
    let builder = CertificateBuilder::new(profile, SerialNumber::from(1u32), validity, public)?;
    let certificate = builder.build::<_, DerSignature>(&signer)?;
    Ok(Identity {
        certificate_pem: certificate.to_pem(LineEnding::LF)?,
        key_pem: key_pem(&key)?,
        certificate_der: certificate.to_der()?,
    })
}

/// A certificate that is its own issuer and may only sign code.
struct SelfSigned(Name);

impl BuilderProfile for SelfSigned {
    fn get_issuer(&self, subject: &Name) -> Name {
        subject.clone()
    }
    fn get_subject(&self) -> Name {
        self.0.clone()
    }
    fn build_extensions(
        &self,
        _: SubjectPublicKeyInfoRef<'_>,
        _: SubjectPublicKeyInfoRef<'_>,
        tbs: &TbsCertificate,
    ) -> builder::Result<Vec<Extension>> {
        let subject = tbs.subject();
        Ok(vec![
            KeyUsage(KeyUsages::DigitalSignature.into()).to_extension(subject, &[])?,
            ExtendedKeyUsage(vec![CODE_SIGNING]).to_extension(subject, &[])?,
        ])
    }
}

/// With the curve named inside: `security import` refuses a key without it, and `SecretKey::to_sec1_pem` leaves it out.
fn key_pem(key: &SecretKey) -> Result<Zeroizing<String>> {
    let private = Zeroizing::new(key.to_bytes());
    let public = key.public_key().to_sec1_point(false);
    let key = sec1::EcPrivateKey {
        private_key: &private,
        parameters: Some(sec1::EcParameters::NamedCurve(P256)),
        public_key: Some(public.as_bytes()),
    };
    Ok(Zeroizing::new(key.to_pem(LineEnding::LF)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If this changes, every user's helper loses access to its own store after the next setup. A library update that
    /// changes one byte of the certificate shows up here: keep the old bytes, never the new number.
    #[test]
    fn the_same_passphrase_gives_the_same_certificate_for_ever() {
        let a = identity("correct horse battery staple", b"salt-for-a-test!").unwrap();
        assert_eq!(
            a.fingerprint(),
            "be5265509c0dc879650a54f7ceff20101e8a3c6fc8e4ff5dd218d3ed257eccc4"
        );
        assert_ne!(
            identity("correct horse battery stapl3", b"salt-for-a-test!")
                .unwrap()
                .fingerprint(),
            a.fingerprint()
        );
        assert_ne!(
            identity("correct horse battery staple", b"another-test-salt")
                .unwrap()
                .fingerprint(),
            a.fingerprint()
        );
    }

    #[test]
    fn a_short_passphrase_is_refused() {
        assert!(identity("short", b"salt-for-a-test!").is_err());
    }
}
