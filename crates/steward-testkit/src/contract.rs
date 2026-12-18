//! The shared tests. A new plug points them at itself; every attack must end in "no" (D50).

use std::sync::{Arc, Mutex};

use base64_lite::encode;
use steward_core::{
    Secret,
    approval::{Approval, Desk},
    model::{Level, Session},
    plug::{Answer, Approver, DeviceId, Lock, Transport, TransportError},
    remote::RemoteApprover,
    request::{Action, Ask, Request},
    service::Service,
};

use crate::fakes::{FakeClock, meta, ports, proof, run, value};

mod base64_lite {
    /// The testkit may depend on the core only, and this is all it needs.
    pub fn encode(bytes: &[u8]) -> String {
        const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bytes
            .chunks(3)
            .flat_map(|c| {
                let n =
                    c.iter().fold(0usize, |n, b| n << 8 | usize::from(*b)) << (8 * (3 - c.len()));
                (0..4).map(move |i| {
                    if i > c.len() {
                        '='
                    } else {
                        char::from(SET[n >> (18 - 6 * i) & 63])
                    }
                })
            })
            .collect()
    }
}

pub const SESSION: Session = Session { pid: 7, started: 1 };

fn sample(secret: &str) -> Ask {
    Ask {
        action: Action::Run,
        secret: secret.into(),
        level: Level::Always,
        program: "/bin/zsh".into(),
        folder: "/work/repo".into(),
        asked_by: "test".into(),
        warnings: Vec::new(),
        body: "true".into(),
    }
}

/// An approval with any proof: what a broken or hostile approver could hand to a lock.
pub fn approval(lock: &str, make_proof: impl Fn(&Request) -> Vec<u8>) -> Approval {
    let mut desk = Desk::default();
    let request = desk.issue(sample("DB_URL_a1b2c3"), [9; 16], 100);
    let answer = Answer::Yes {
        request: request.hash(),
        lock: lock.into(),
        proof: make_proof(&request),
    };
    desk.check(&request, Ok(answer), 100).unwrap()
}

/// A lock opens nothing without its own approver's proof. `good`: a proof the lock must accept, when a test can make one.
pub fn lock_contract(lock: &dyn Lock, good: Option<&dyn Fn(&Request) -> Vec<u8>>) {
    let key = Secret::new((0..32).collect());
    let sealed = lock.seal(&key).expect("sealing asks nobody");
    assert!(
        !sealed.windows(8).any(|w| w == &key.expose()[..8]),
        "the sealed copy holds the key"
    );
    for (what, bad) in [
        ("no proof", Vec::new()),
        ("a made-up proof", vec![0xff; 40]),
    ] {
        assert!(
            lock.open(&sealed, approval(lock.id(), |_| bad.clone()))
                .is_err(),
            "opened with {what}"
        );
    }
    let Some(good) = good else { return };
    assert_eq!(
        lock.open(&sealed, approval(lock.id(), good))
            .expect("a good proof opens")
            .expose(),
        key.expose()
    );
    let mut damaged = sealed.clone();
    damaged.truncate(3);
    assert!(
        lock.open(&damaged, approval(lock.id(), good)).is_err(),
        "opened a damaged copy"
    );
}

/// What goes wrong on the way to the other device and back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attack {
    None,
    ChangedRequest,
    OldAnswer,
    RepeatedAnswer,
    AnswerForAnotherSecret,
    UnknownDevice,
    LostConnection,
    Silence,
    Garbage,
    /// A yes the device never gave.
    ForgedYes,
}

pub const ATTACKS: [Attack; 9] = [
    Attack::ChangedRequest,
    Attack::OldAnswer,
    Attack::RepeatedAnswer,
    Attack::AnswerForAnotherSecret,
    Attack::UnknownDevice,
    Attack::LostConnection,
    Attack::Silence,
    Attack::Garbage,
    Attack::ForgedYes,
];

/// A device whose owner says yes to whatever text arrives.
pub fn device_says_yes(device: &str, text: &[u8]) -> Vec<u8> {
    let request = Request::parse(std::str::from_utf8(text).unwrap()).unwrap();
    reply(device, &request.hash(), &proof("mac", &request.hash()))
}

fn reply(device: &str, hash: &[u8; 32], proof: &[u8]) -> Vec<u8> {
    format!(
        r#"{{"device":"{device}","yes":true,"request":"{}","lock":"mac","proof":"{}"}}"#,
        encode(hash),
        encode(proof)
    )
    .into_bytes()
}

/// Delivers messages to a device that says yes, and misbehaves on purpose.
#[derive(Debug)]
pub struct Hostile {
    pub attack: Attack,
    pub clock: Arc<FakeClock>,
    pub last: Mutex<Option<Vec<u8>>>,
}

impl Transport for Hostile {
    fn exchange(
        &self,
        to: &DeviceId,
        message: &[u8],
        _until: u64,
    ) -> Result<Vec<u8>, TransportError> {
        let text = String::from_utf8(message.to_vec()).unwrap();
        let honest = device_says_yes(&to.0, message);
        let before = self.last.lock().unwrap().replace(honest.clone());
        match self.attack {
            Attack::None => Ok(honest),
            Attack::ChangedRequest => Ok(device_says_yes(
                &to.0,
                text.replace("true", "true;").as_bytes(),
            )),
            Attack::OldAnswer => {
                self.clock.advance(61);
                Ok(honest)
            }
            // The first exchange is honest, so there is an answer to repeat.
            Attack::RepeatedAnswer => Ok(before.unwrap_or(honest)),
            Attack::AnswerForAnotherSecret => Ok(device_says_yes(
                &to.0,
                text.replace("DB_URL_a1b2c3", "OTHER_a1b2c3").as_bytes(),
            )),
            Attack::UnknownDevice => Ok(device_says_yes("someone-else", message)),
            Attack::LostConnection => Err(TransportError::Lost("cut".into())),
            Attack::Silence => Err(TransportError::Timeout),
            Attack::Garbage => Ok(b"{\"yes\":true}".to_vec()),
            Attack::ForgedYes => Ok(reply(
                &to.0,
                &Request::parse(&text).unwrap().hash(),
                b"made up",
            )),
        }
    }
}

/// Runs "always ask" over an approver. Honest: it runs. Under attack: it does not, and the value stays shut.
pub fn attack_contract(
    attack: Attack,
    approver: impl Fn(Arc<FakeClock>, Attack) -> Arc<dyn Approver>,
) {
    let clock = FakeClock::at(1_000);
    let (ports, _) = ports(&clock, approver(clock.clone(), attack));
    let service = Service::new(ports);
    service
        .add(meta("DB_URL_a1b2c3", Level::Always), &value())
        .unwrap();
    let go = || service.run(&run(&["DB_URL_a1b2c3"], "true"), Some(SESSION), |_| None);
    if attack == Attack::None || attack == Attack::RepeatedAnswer {
        assert!(go().is_ok(), "an honest answer must run");
    }
    if attack != Attack::None {
        assert!(go().is_err(), "{attack:?} ran");
    }
}

/// Every attack on a transport ends in "no". `wrap` puts the real transport between the core and the hostile wire.
pub fn transport_contract(wrap: impl Fn(Arc<dyn Transport>) -> Arc<dyn Transport>) {
    for attack in ATTACKS.into_iter().chain([Attack::None]) {
        attack_contract(attack, |clock, attack| {
            let wire = Arc::new(Hostile {
                attack,
                clock,
                last: Mutex::default(),
            });
            Arc::new(RemoteApprover::new(DeviceId("phone".into()), wrap(wire)))
        });
    }
}
