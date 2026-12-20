//! The shared tests. A new plug points them at itself; every attack must end in "no" (D50).

use std::sync::{Arc, Mutex};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use steward_core::{
    Fail, Secret,
    approval::{Approval, Desk, Given},
    asks,
    check::Verdict,
    model::{GrantKind, Level, Rule, RuleKind, Session, Who, Workspace},
    plug::{Answer, Approver, DeviceId, Lock, Proof, Transport, TransportError},
    question::{Needs, Question},
    remote::RemoteApprover,
    request::Request,
    service::{Edit, NewSecret, Service},
};

use crate::fakes::{FakeClock, as_offered, clear, looked, meta, ports, proof, risky, run, value};

pub const SESSION: Session = Session { pid: 7, started: 1 };

/// The question of that name, as [`asks::examples`] has it.
pub fn example(name: &str) -> Question {
    let found = asks::examples().into_iter().find(|(n, _)| *n == name);
    found.unwrap_or_else(|| panic!("no example {name}")).1
}

/// An approval with any proof: what a broken or hostile approver could hand to a lock. Another `nonce`, another request.
pub fn approval(
    lock: &str,
    nonce: u8,
    mut make_proof: impl FnMut(&Request) -> Vec<u8>,
) -> Approval {
    let mut desk = Desk::default();
    let request = desk
        .issue(example("run, always ask"), [nonce; 16], 100)
        .unwrap();
    let answer = Answer::Yes {
        request: request.hash(),
        filled: as_offered(request.question(), b""),
        proof: Proof::Lock {
            lock: lock.into(),
            proof: make_proof(&request),
        },
    };
    match desk.check(&request, Ok(answer), 100).unwrap().0 {
        Given::Lock(approval) => approval,
        Given::Click(_) => panic!("a click where a lock was named"),
    }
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

/// A device whose owner says yes to whatever text arrives, and fills it in as offered.
pub fn device_says_yes(device: &str, text: &[u8]) -> Vec<u8> {
    let request = Request::parse(std::str::from_utf8(text).unwrap()).unwrap();
    reply(device, &request, &proof("mac", &request.hash()))
}

fn reply(device: &str, request: &Request, proof: &[u8]) -> Vec<u8> {
    let filled = as_offered(request.question(), b"");
    let list = |items: Vec<String>| format!("{{{}}}", items.join(","));
    let picks = list(
        filled
            .picks
            .iter()
            .map(|(k, v)| format!("{k:?}:{v:?}"))
            .collect(),
    );
    let ticks = list(
        filled
            .ticks
            .iter()
            .map(|(k, v)| format!("{k:?}:{v:?}"))
            .collect(),
    );
    format!(
        r#"{{"device":"{device}","yes":true,"request":"{}","lock":"mac","proof":"{}","picks":{picks},"ticks":{ticks}}}"#,
        B64.encode(request.hash()),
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
            Attack::ChangedRequest => Ok(device_says_yes(
                &to.0,
                text.replacen("\"no\":\"", "\"no\":\"not ", 1).as_bytes(),
            )),
            Attack::OldAnswer => {
                self.clock.advance(steward_core::approval::ASK_SECONDS + 1);
                Ok(honest)
            }
            // The first exchange is honest, so there is an answer to repeat.
            Attack::RepeatedAnswer => Ok(before.unwrap_or(honest)),
            Attack::AnswerForAnotherSecret => Ok(device_says_yes(
                &to.0,
                text.replace(NAME, "OTHER_a1b2c3")
                    .replace(OPEN, "OTHER_a1b2c3")
                    .as_bytes(),
            )),
            Attack::UnknownDevice => Ok(device_says_yes("someone-else", message)),
            Attack::LostConnection => Err(TransportError::Lost("cut".into())),
            Attack::Silence => Err(TransportError::Timeout),
            Attack::Garbage => Ok(b"{\"yes\":true}".to_vec()),
            Attack::ForgedYes => Ok(reply(&to.0, &Request::parse(&text).unwrap(), b"made up")),
        }
    }
}

type Act = (&'static str, fn(&Service) -> Result<(), Fail>);

const NAME: &str = "DB_URL_a1b2c3";

fn here() -> Workspace {
    Workspace {
        root: "/elsewhere".into(),
        main_root: None,
    }
}

/// Everything that needs a yes. A new operation that asks the person belongs here. Not those that take a value: one is
/// typed on this Mac only.
const ACTS: [Act; 12] = [
    ("run", |s| {
        s.run(&run(&[NAME], "true"), Some(SESSION), clear, |_| None)
            .map(drop)
    }),
    ("run a risky one", |s| {
        s.run(
            &run(&[OPEN], "true"),
            Some(SESSION),
            |_, _| looked(risky()),
            |_| None,
        )
        .map(drop)
    }),
    ("run a refused one once", |s| {
        let refused = s.run(
            &run(&[NAME], "true"),
            Some(SESSION),
            |_, _| {
                looked(Verdict::Refuse(steward_core::check::Refusal::Rule {
                    name: NAME.into(),
                    id: 1,
                    text: "made up".into(),
                }))
            },
            |_| None,
        );
        assert!(refused.is_err());
        s.run_once(Some(SESSION))
    }),
    ("describe", |s| {
        let edit = Edit {
            description: Some("another".into()),
            ..Edit::default()
        };
        s.edit(NAME, Who::Agent, edit).map(drop)
    }),
    ("weaken the level", |s| {
        let edit = Edit {
            level: Some(Level::Session),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit).map(drop)
    }),
    ("drop the level", |s| {
        let edit = Edit {
            level: Some(Level::Open),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit).map(drop)
    }),
    ("widen the programs", |s| {
        let edit = Edit {
            programs: Some(vec![]),
            ..Edit::default()
        };
        s.edit(NAME, Who::Person, edit).map(drop)
    }),
    ("add a rule for Claude", |s| {
        s.rule_add(NAME, Who::Agent, RuleKind::Ask, "another")
            .map(drop)
    }),
    ("remove a rule", |s| {
        s.rule_remove(NAME, Who::Person, 1).map(drop)
    }),
    ("allow", |s| {
        s.allow(NAME, Who::Person, &here(), Some(GrantKind::Path))
            .map(drop)
    }),
    ("add a lock", |s| {
        s.set_lock(NAME, "passkey", true).map(drop)
    }),
    ("remove", |s| s.remove(NAME, Who::Person)),
];

/// A secret with no prompt, beside the protected one.
const OPEN: &str = "TOKEN_z9y8x7";

/// A protected secret with a limit of each kind, and one with no prompt.
fn fill(service: &Service, what: &str) {
    let mut secret = meta(NAME, Level::Always);
    if !what.starts_with("run") {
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
    service.add(meta(OPEN, Level::Open), &value()).unwrap();
}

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
        fill(&service, what);
        if attack == Attack::None {
            act(&service).unwrap_or_else(|e| panic!("{what}: an honest answer must count: {e}"));
            continue;
        }
        if attack == Attack::RepeatedAnswer {
            // An honest yes first, so there is an answer to repeat.
            let other = Workspace {
                root: "/work/other".into(),
                main_root: None,
            };
            let first = service.allow(NAME, Who::Person, &other, None);
            assert!(first.is_ok(), "an honest answer must count");
        }
        let before = store.data.lock().unwrap().clone();
        assert!(act(&service).is_err(), "{attack:?}: {what} happened");
        assert_eq!(*store.data.lock().unwrap(), before, "{attack:?}: {what}");
    }
}

/// A place (D81) is never offered what it cannot answer, and no value comes from another device.
pub fn place_contract(place: &Arc<dyn Approver>) {
    let clock = FakeClock::at(1_000);
    let (ports, store) = ports(&clock, place.clone());
    let service = Service::new(ports);
    fill(&service, "");
    let before = store.data.lock().unwrap().clone();
    if place.strongest() < Needs::Touch {
        for (what, act) in ACTS {
            let needs_a_touch =
                !["describe", "add a rule for Claude", "run a risky one"].contains(&what);
            if needs_a_touch {
                assert!(act(&service).is_err(), "{what} happened with a click");
            }
        }
        assert_eq!(*store.data.lock().unwrap(), before);
    }
}

/// A value that did not come from a window of this Mac is not stored.
pub fn no_value_from_afar(place: Arc<dyn Approver>) {
    let (ports, store) = ports(&FakeClock::at(1_000), place);
    let asked = NewSecret {
        base: "KEY".into(),
        description: "made up".into(),
        home: "/work/repo".into(),
        by: Who::Agent,
        level: None,
        programs: vec![],
        rules: vec![],
    };
    assert!(Service::new(ports).add_asked(asked).is_err());
    assert_eq!(store.data.lock().unwrap().secrets, []);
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
    no_value_from_afar(Arc::new(RemoteApprover::new(
        DeviceId("phone".into()),
        wrap(Arc::new(Hostile {
            attack: Attack::None,
            clock: FakeClock::at(1_000),
            last: Mutex::default(),
        })),
    )));
}
