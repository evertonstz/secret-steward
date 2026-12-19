//! The shared tests. A new plug points them at itself; every attack must end in "no" (D50).

use std::sync::{Arc, Mutex};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use steward_core::{
    Fail, Secret,
    approval::{Approval, Desk},
    model::{GrantKind, Level, Rule, RuleKind, Session, Who},
    plug::{Answer, Approver, DeviceId, Lock, Transport, TransportError},
    remote::RemoteApprover,
    request::{Action, Ask, Request},
    service::{Edit, Service},
};

use crate::fakes::{FakeClock, meta, ports, proof, run, value};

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

/// An approval with any proof: what a broken or hostile approver could hand to a lock. Another `nonce`, another request.
pub fn approval(
    lock: &str,
    nonce: u8,
    mut make_proof: impl FnMut(&Request) -> Vec<u8>,
) -> Approval {
    let mut desk = Desk::default();
    let request = desk.issue(sample("DB_URL_a1b2c3"), [nonce; 16], 100);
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
            lock.open(&sealed, approval(lock.id(), 0, |_| bad.clone()))
                .is_err(),
            "opened with {what}"
        );
    }
    let Some(good) = good else { return };
    let mut used = Vec::new();
    let first = approval(lock.id(), 1, |r| {
        let proof = good(r);
        used.clone_from(&proof);
        proof
    });
    assert_eq!(
        lock.open(&sealed, first)
            .expect("a good proof opens")
            .expose(),
        key.expose()
    );
    assert!(
        lock.open(&sealed, approval(lock.id(), 1, |_| used.clone()))
            .is_err(),
        "a proof opened twice"
    );
    let mut damaged = sealed.clone();
    damaged.truncate(3);
    assert!(
        lock.open(&damaged, approval(lock.id(), 2, good)).is_err(),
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
        B64.encode(hash),
        B64.encode(proof)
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
            Attack::ChangedRequest => Ok(device_says_yes(&to.0, format!("{text};").as_bytes())),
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

type Act = (&'static str, fn(&Service) -> Result<(), Fail>);

const NAME: &str = "DB_URL_a1b2c3";

/// Everything that needs a yes. A new operation that asks the person belongs here.
const ACTS: [Act; 9] = [
    ("run", |s| {
        s.run(&run(&[NAME], "true"), Some(SESSION), |_| None)
            .map(drop)
    }),
    ("weaken the level", |s| {
        let edit = Edit {
            level: Some(Level::Session),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit, None).map(drop)
    }),
    ("drop the level", |s| {
        let edit = Edit {
            level: Some(Level::Open),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit, None).map(drop)
    }),
    ("widen the programs", |s| {
        let edit = Edit {
            programs: Some(vec![]),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit, None).map(drop)
    }),
    ("remove a rule", |s| {
        s.rule_remove(NAME, Who::Person, 1, None).map(drop)
    }),
    ("grant", |s| {
        s.grant(NAME, "/", GrantKind::Path, Who::Person, None)
            .map(drop)
    }),
    ("add a lock", |s| {
        s.set_lock(NAME, "passkey", true, None).map(drop)
    }),
    ("replace the value", |s| {
        s.set_value(NAME, None, || {
            Ok(Secret::new(b"another made-up one".to_vec()))
        })
        .map(drop)
    }),
    ("remove", |s| s.remove(NAME, None)),
];

/// Runs everything that needs a yes over an approver. Honest: it happens. Under attack: it does not, and the store
/// keeps every byte.
pub fn attack_contract(
    attack: Attack,
    approver: impl Fn(Arc<FakeClock>, Attack) -> Arc<dyn Approver>,
) {
    for (what, act) in ACTS {
        let clock = FakeClock::at(1_000);
        let (ports, store) = ports(&clock, approver(clock.clone(), attack));
        let service = Service::new(ports);
        let mut secret = meta(NAME, Level::Always);
        if what != "run" {
            secret.programs = vec!["psql".into()];
        }
        secret.rules = vec![Rule {
            id: 1,
            kind: RuleKind::Block,
            text: "made up".into(),
            by: Who::Person,
            at: 0,
        }];
        service.add(secret, &value()).unwrap();
        if attack == Attack::None {
            act(&service).unwrap_or_else(|e| panic!("{what}: an honest answer must count: {e}"));
            continue;
        }
        if attack == Attack::RepeatedAnswer {
            // An honest yes first, so there is an answer to repeat.
            let first = service.grant(NAME, "/work/other", GrantKind::Path, Who::Person, None);
            assert!(first.is_ok(), "an honest answer must count");
        }
        let before = store.data.lock().unwrap().clone();
        assert!(act(&service).is_err(), "{attack:?}: {what} happened");
        assert_eq!(*store.data.lock().unwrap(), before, "{attack:?}: {what}");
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
