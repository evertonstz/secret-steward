//! Pairing a tab with a passkey, and what a paired tab's yes is worth (D151, D152). No real authenticator: the keys
//! are made-up P-256 keys, and the authenticator and client data are built by hand as an authenticator would.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::sync::{Arc, atomic::Ordering};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use common::{
    Authenticator, FakePasskeys, Making, TabKey, ask, hex, key, link, pair, pair_start, paired,
    place_with, post, request, yes,
};
use p256::ecdsa::signature::Verifier as _;
use steward_core::{
    approval::{Desk, Given},
    plug::{Answer, Clock as _, Proof},
};
use steward_testkit::{contract::example, fakes::FakeClock};
use steward_web::WebPlace;

const HOST: &str = "localhost:8000";
const ORIGIN: &str = "http://localhost:8000";
const CLICK: &str = "run, risky with an open secret";

/// A page with one passkey added, and the server running.
fn page() -> (
    Arc<FakeClock>,
    Arc<WebPlace>,
    Authenticator,
    Arc<FakePasskeys>,
) {
    let clock = FakeClock::at(1_000);
    let passkey = Authenticator::new(7);
    let keys = Arc::new(FakePasskeys::default());
    keys.keys.lock().unwrap().push(passkey.listed());
    let place = place_with(&clock, keys.clone());
    place.open().unwrap();
    (clock, place, passkey, keys)
}

fn good(challenge: Vec<u8>) -> Making<'static> {
    Making {
        kind: "webauthn.get",
        challenge,
        origin: ORIGIN.into(),
        site: "localhost",
        flags: 0x05,
    }
}

#[test]
fn a_good_assertion_pairs_the_tab() {
    let (_, place, passkey, _) = page();
    let l = place.link().unwrap();
    assert!(!paired(&l, HOST));
    let (_, offered) = pair_start(&l, HOST, &TabKey(key(1)));
    assert_eq!(offered["rpId"], "localhost");
    assert_eq!(offered["credIds"], serde_json::json!([passkey.cred_id()]));
    assert_eq!(pair(&l, HOST, &passkey, &TabKey(key(1))), 204);
    assert!(paired(&l, HOST));
    let state: steward_wire::PairState =
        serde_json::from_str(&common::get(&l, HOST, "/v1/pair/state").body).unwrap();
    assert_eq!(state.passkeys, 1);
}

#[test]
fn the_pairing_challenge_is_bound_to_the_tab_key() {
    let (_, place, _, _) = page();
    let l = place.link().unwrap();
    let (a, _) = pair_start(&l, HOST, &TabKey(key(1)));
    let (b, _) = pair_start(&l, HOST, &TabKey(key(1)));
    assert_ne!(a, b, "a challenge is fresh");
    let bad = post(&l, HOST, "/v1/pair/start", r#"{"v":1,"tabKey":"AAAA"}"#);
    assert_eq!(bad.code, 400, "not a P-256 point");
}

/// Spoils one thing of an assertion; `Some`: another authenticator makes it.
type Spoil = Box<dyn Fn(&mut Making<'static>) -> Option<&'static Authenticator>>;

/// Each way an assertion can be wrong, on a fresh link each: none pairs.
#[test]
fn a_wrong_assertion_never_pairs() {
    let (clock, place, passkey, _) = page();
    let stranger = Authenticator::new(9);
    let tab = TabKey(key(1));
    let leaked: &'static Authenticator = Box::leak(Box::new(stranger));
    let cases: Vec<(&str, Spoil)> = vec![
        (
            "another challenge",
            Box::new(|m| {
                m.challenge = vec![1; 32];
                None
            }),
        ),
        (
            "the ceremony of making a passkey",
            Box::new(|m| {
                m.kind = "webauthn.create";
                None
            }),
        ),
        (
            "another origin",
            Box::new(|m| {
                m.origin = "http://localhost:9999".into();
                None
            }),
        ),
        (
            "another site",
            Box::new(|m| {
                m.site = "evil.example";
                None
            }),
        ),
        (
            "nobody present",
            Box::new(|m| {
                m.flags = 0x04;
                None
            }),
        ),
        (
            "nobody verified",
            Box::new(|m| {
                m.flags = 0x01;
                None
            }),
        ),
        (
            "a passkey the page does not know",
            Box::new(move |_| Some(leaked)),
        ),
    ];
    for (what, spoil) in cases {
        let l = place.link().unwrap();
        let (challenge, _) = pair_start(&l, HOST, &tab);
        let mut m = good(challenge);
        let by = spoil(&mut m).unwrap_or(&passkey);
        assert_eq!(
            post(&l, HOST, "/v1/pair", &by.assert(&m).to_string()).code,
            403,
            "{what}"
        );
        assert!(!paired(&l, HOST), "{what}");
    }

    // A signature by another key, under the known passkey's id.
    let l = place.link().unwrap();
    let (challenge, _) = pair_start(&l, HOST, &tab);
    let forger = Authenticator {
        key: key(9),
        id: passkey.id.clone(),
    };
    assert_eq!(
        post(
            &l,
            HOST,
            "/v1/pair",
            &forger.assert(&good(challenge)).to_string()
        )
        .code,
        403
    );
    assert!(!paired(&l, HOST));

    // A broken signature.
    let l = place.link().unwrap();
    let (challenge, _) = pair_start(&l, HOST, &tab);
    let mut body = passkey.assert(&good(challenge));
    body["signature"] = B64URL
        .encode([0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01])
        .into();
    assert_eq!(post(&l, HOST, "/v1/pair", &body.to_string()).code, 403);
    assert!(!paired(&l, HOST));

    // A challenge used once already, by a failed try: the right assertion for it comes too late.
    let l = place.link().unwrap();
    let (challenge, _) = pair_start(&l, HOST, &tab);
    let right = passkey.assert(&good(challenge.clone()));
    let mut wrong = right.clone();
    wrong["signature"] = body["signature"].clone();
    assert_eq!(post(&l, HOST, "/v1/pair", &wrong.to_string()).code, 403);
    assert_eq!(
        post(&l, HOST, "/v1/pair", &right.to_string()).code,
        403,
        "a challenge counted twice"
    );
    assert!(!paired(&l, HOST));

    // An expired challenge.
    let l = place.link().unwrap();
    let (challenge, _) = pair_start(&l, HOST, &tab);
    clock.advance(121);
    assert_eq!(
        post(
            &l,
            HOST,
            "/v1/pair",
            &passkey.assert(&good(challenge)).to_string()
        )
        .code,
        403
    );
    assert!(!paired(&l, HOST));

    // An assertion for another link's challenge: neither link pairs.
    let (a, b) = (place.link().unwrap(), place.link().unwrap());
    let (challenge, _) = pair_start(&a, HOST, &tab);
    assert_eq!(
        post(
            &b,
            HOST,
            "/v1/pair",
            &passkey.assert(&good(challenge)).to_string()
        )
        .code,
        403
    );
    assert!(!paired(&a, HOST) && !paired(&b, HOST));

    // No pairing started at all.
    let l = place.link().unwrap();
    assert_eq!(
        post(
            &l,
            HOST,
            "/v1/pair",
            &passkey.assert(&good(vec![0; 32])).to_string()
        )
        .code,
        403
    );
}

/// A paired tab's yes: what it is signed over, and by whom.
#[test]
fn only_a_paired_tabs_signature_over_this_request_is_a_yes() {
    let (clock, place, passkey, _) = page();
    let tab = TabKey(key(1));
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &tab), 204);
    let other_link = place.link().unwrap();
    let elsewhere = request(CLICK, &clock, 99).hash();
    let cases: [(&str, &dyn Fn(&[u8; 32]) -> common::Reply); 5] = [
        ("a signature over another request", &|id| {
            yes(&l, HOST, id, &tab, &elsewhere)
        }),
        ("a signature by another key", &|id| {
            yes(&l, HOST, id, &TabKey(key(2)), id)
        }),
        ("the right signature from another link", &|id| {
            yes(&other_link, HOST, id, &tab, id)
        }),
        ("no signature", &|id| {
            post(
                &l,
                HOST,
                "/v1/answers",
                &format!(r#"{{"v":1,"id":"{}","yes":true}}"#, hex(id)),
            )
        }),
        ("a signature that is no signature", &|id| {
            post(
                &l,
                HOST,
                "/v1/answers",
                &format!(r#"{{"v":1,"id":"{}","yes":true,"sig":"AAAA"}}"#, hex(id)),
            )
        }),
    ];
    for (i, (what, send)) in cases.iter().enumerate() {
        let req = request(CLICK, &clock, u8::try_from(i).unwrap());
        let asking = ask(&place, &req);
        let _ = link(&place);
        let r = send(&req.hash());
        assert_eq!(r.body, "\"unknown\"", "{what}");
        assert!(
            matches!(asking.join().unwrap(), Ok(Answer::No { words: None })),
            "{what}"
        );
    }

    let mut desk = Desk::default();
    let req = desk.issue(example(CLICK), [50; 16], clock.now()).unwrap();
    let asking = ask(&place, &req);
    let _ = link(&place);
    assert_eq!(
        yes(&l, HOST, &req.hash(), &tab, &req.hash()).body,
        "\"taken\""
    );
    let said = asking.join().unwrap();
    assert!(
        matches!(&said, Ok(Answer::Yes { proof: Proof::Click, request, .. }) if *request == req.hash())
    );
    assert!(matches!(
        desk.check(&req, said, clock.now()),
        Ok((Given::Click(_), _))
    ));
}

/// Picks and ticks reach the core as the tab sent them, and the core checks them like any place's.
#[test]
fn a_paired_tabs_picks_are_checked_by_the_core() {
    let (clock, place, passkey, _) = page();
    let tab = TabKey(key(1));
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &tab), 204);
    // Every question a click answers, filled in as offered, then with a choice it never offered.
    let mut nonce = 0u8;
    for (name, question) in steward_core::asks::examples() {
        let takes_value = question
            .parts
            .iter()
            .any(|p| matches!(p, steward_core::question::Part::Value { .. }));
        if question.needs() != steward_core::question::Needs::Click || takes_value {
            continue;
        }
        let offered = steward_testkit::fakes::as_offered(&question, b"");
        let mut spoiled = (offered.picks.clone(), offered.ticks.clone());
        match spoiled.1.values_mut().next() {
            Some(ticks) => ticks.push("made-up".into()),
            None => {
                spoiled.0.insert("made-up".into(), "made-up".into());
            }
        }
        for ((picks, ticks), counts) in [
            ((offered.picks.clone(), offered.ticks.clone()), true),
            (spoiled, false),
        ] {
            nonce += 1;
            let mut desk = Desk::default();
            let req = desk.issue(example(name), [nonce; 16], clock.now()).unwrap();
            let asking = ask(&place, &req);
            let _ = link(&place);
            let choices = steward_wire::Choices {
                picks: picks.clone(),
                ticks: ticks.clone(),
            };
            let body = serde_json::json!({
                "v": 1, "id": hex(&req.hash()), "yes": true, "sig": tab.sign_yes(&req.hash(), &choices),
                "picks": picks, "ticks": ticks,
            });
            assert_eq!(
                post(&l, HOST, "/v1/answers", &body.to_string()).body,
                "\"taken\""
            );
            let checked = desk.check(&req, asking.join().unwrap(), clock.now());
            assert_eq!(checked.is_ok(), counts, "{name}: {picks:?} {ticks:?}");
        }
    }
    assert!(nonce >= 8, "too few questions a click answers");
}

/// Posts a new passkey, and types `code` for `cred_id` while the Mac asks, as the page does (D154).
fn add_typing(
    keys: &FakePasskeys,
    l: &steward_web::Link,
    body: &str,
    cred_id: &str,
    code: &str,
) -> u16 {
    let asked = keys.added.lock().unwrap().len();
    let adding = {
        let (l, body) = (l.clone(), body.to_owned());
        std::thread::spawn(move || post(&l, HOST, "/v1/passkey", &body).code)
    };
    let since = std::time::Instant::now();
    while keys.added.lock().unwrap().len() == asked {
        if adding.is_finished() {
            return adding.join().unwrap();
        }
        assert!(since.elapsed().as_secs() < 10, "the Mac was never asked");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(common::type_code(l, HOST, cred_id, code), 204);
    adding.join().unwrap()
}

fn made(challenge: &[u8], kind: &str, origin: &str) -> String {
    B64URL.encode(
        serde_json::json!({ "type": kind, "challenge": B64URL.encode(challenge), "origin": origin }).to_string(),
    )
}

fn passkey_start(l: &steward_web::Link) -> Vec<u8> {
    let r = post(l, HOST, "/v1/passkey/start", r#"{"v":1}"#);
    assert_eq!(r.code, 200, "{}", r.body);
    let v: steward_wire::PasskeyChallenge = serde_json::from_str(&r.body).unwrap();
    assert_eq!(v.rp_id, "localhost");
    assert_eq!(B64URL.decode(&v.user_id).unwrap().len(), 16);
    B64URL.decode(v.challenge).unwrap()
}

fn new_passkey(cred: &Authenticator, client_data: &str, public_key: &str) -> String {
    serde_json::json!({ "v": 1, "credId": cred.cred_id(), "publicKey": public_key, "clientData": client_data })
        .to_string()
}

#[test]
fn a_passkey_is_added_only_with_a_good_client_data_a_p256_key_and_the_persons_yes() {
    let (clock, place, _, keys) = page();
    let new = Authenticator::new(3);
    let spki = B64URL.encode(new.spki());
    // An Ed25519 key, as SubjectPublicKeyInfo: a key, but not one the page can check.
    let ed25519 = B64URL.encode(
        [
            &[
                0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
            ][..],
            &[5; 32],
        ]
        .concat(),
    );
    let bad: [(&str, &dyn Fn(&[u8]) -> String); 7] = [
        ("another challenge", &|_| {
            new_passkey(&new, &made(&[1; 32], "webauthn.create", ORIGIN), &spki)
        }),
        ("the ceremony of signing in", &|c| {
            new_passkey(&new, &made(c, "webauthn.get", ORIGIN), &spki)
        }),
        ("another origin", &|c| {
            new_passkey(
                &new,
                &made(c, "webauthn.create", "http://localhost:1"),
                &spki,
            )
        }),
        ("client data that is not JSON", &|_| {
            new_passkey(&new, &B64URL.encode("nonsense"), &spki)
        }),
        ("an Ed25519 key", &|c| {
            new_passkey(&new, &made(c, "webauthn.create", ORIGIN), &ed25519)
        }),
        ("no key at all", &|c| {
            new_passkey(
                &new,
                &made(c, "webauthn.create", ORIGIN),
                &B64URL.encode([4; 65]),
            )
        }),
        ("text that is no base64url", &|c| {
            new_passkey(&new, &made(c, "webauthn.create", ORIGIN), "a+b/c=")
        }),
    ];
    let l = place.link().unwrap();
    for (what, body) in bad {
        let challenge = passkey_start(&l);
        assert_eq!(
            post(&l, HOST, "/v1/passkey", &body(&challenge)).code,
            403,
            "{what}"
        );
    }
    // Without a challenge, or with one that expired.
    let good = |c: &[u8]| new_passkey(&new, &made(c, "webauthn.create", ORIGIN), &spki);
    assert_eq!(post(&l, HOST, "/v1/passkey", &good(&[0; 32])).code, 403);
    let challenge = passkey_start(&l);
    clock.advance(121);
    assert_eq!(post(&l, HOST, "/v1/passkey", &good(&challenge)).code, 403);
    assert!(
        keys.added.lock().unwrap().is_empty(),
        "the person was asked about a passkey that does not hold"
    );

    // The person says no.
    keys.person_says_no.store(true, Ordering::SeqCst);
    let challenge = passkey_start(&l);
    assert_eq!(post(&l, HOST, "/v1/passkey", &good(&challenge)).code, 403);
    assert_eq!(keys.added.lock().unwrap().len(), 1);

    // The person says yes, but the page typed another code than the Mac showed (D154): not added.
    keys.person_says_no.store(false, Ordering::SeqCst);
    let challenge = passkey_start(&l);
    assert_eq!(
        add_typing(&keys, &l, &good(&challenge), &new.cred_id(), "0000-0000"),
        403
    );
    assert_eq!(
        keys.keys.lock().unwrap().len(),
        1,
        "no new passkey with a wrong code"
    );
    // No code at all: `the_code_may_come_after_the_yes_at_the_mac`.

    // The right code, typed in small letters without its dash; the challenge is spent with it.
    let challenge = passkey_start(&l);
    assert_eq!(
        add_typing(&keys, &l, &good(&challenge), &new.cred_id(), "abcd1234"),
        204
    );
    assert_eq!(post(&l, HOST, "/v1/passkey", &good(&challenge)).code, 403);
    let added = keys.added.lock().unwrap();
    assert_eq!(added.len(), 3);
    let (id, public_key, said) = &added[2];
    assert_eq!(
        (id.as_str(), public_key.as_str()),
        (new.cred_id().as_str(), spki.as_str())
    );
    assert_eq!(said, "1970-01-01 00:18 UTC on http://localhost:8000");
    drop(added);
    // It pairs a tab now.
    assert_eq!(pair(&l, HOST, &new, &TabKey(key(1))), 204);
}

/// The choices are signed: one changed on the way after the tab signed is no yes, even a valid one.
#[test]
fn choices_changed_after_signing_are_refused() {
    let (clock, place, passkey, _) = page();
    let tab = TabKey(key(1));
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &tab), 204);
    // No question a click answers has choices today; a pick added on the way stands for any change.
    let signed = steward_wire::Choices::default();
    let mut sent = signed.clone();
    sent.picks.insert("level".into(), "open".into());
    let name = CLICK;
    let req = request(name, &clock, 1);
    let asking = ask(&place, &req);
    let _ = link(&place);
    let body = serde_json::json!({
        "v": 1, "id": hex(&req.hash()), "yes": true, "sig": tab.sign_yes(&req.hash(), &signed),
        "picks": sent.picks, "ticks": sent.ticks,
    });
    assert_eq!(
        post(&l, HOST, "/v1/answers", &body.to_string()).body,
        "\"unknown\""
    );
    assert!(matches!(
        asking.join().unwrap(),
        Ok(Answer::No { words: None })
    ));
}

/// The bytes a tab signs, for the page's own test: a fixed request hash and fixed choices.
#[test]
fn the_signed_bytes_of_a_yes_are_fixed() {
    let choices = steward_wire::Choices {
        picks: [("level".to_owned(), "session".to_owned())].into(),
        ticks: [("rules".to_owned(), vec!["2".to_owned(), "1".to_owned()])].into(),
    };
    let signed = steward_web::signed_yes(&[0xab; 32], &choices).unwrap();
    assert_eq!(
        hex(&signed),
        concat!(
            "737465776172642d7965732f763100",
            "abababababababababababababababababababababababababababababababab",
            "7b227069636b73223a7b226c6576656c223a2273657373696f6e227d2c227469636b73223a7b2272756c6573223a5b2232222c2231225d7d7d",
        )
    );
    assert_eq!(
        &signed[47..],
        br#"{"picks":{"level":"session"},"ticks":{"rules":["2","1"]}}"#
    );
    // Signed by the made-up key of seed 1, and checked as the page checks it.
    let tab = TabKey(key(1));
    let sig = B64URL.decode(tab.sign_yes(&[0xab; 32], &choices)).unwrap();
    assert_eq!(sig.len(), 64);
    let sig = p256::ecdsa::Signature::from_slice(&sig).unwrap();
    assert!(tab.0.verifying_key().verify(&signed, &sig).is_ok());
    let empty = steward_web::signed_yes(&[0; 32], &steward_wire::Choices::default()).unwrap();
    assert_eq!(&empty[47..], br#"{"picks":{},"ticks":{}}"#);
}

/// Every watching tab hears how many passkeys there are when one is added, and when the program says they changed.
#[test]
fn tabs_hear_when_the_passkeys_change() {
    let (_, place, _, keys) = page();
    let l = place.link().unwrap();
    let mut tab = common::Stream::of(&l, HOST);
    assert!(matches!(tab.next(), steward_wire::Event::Hello { .. }));
    let new = Authenticator::new(3);
    let challenge = passkey_start(&l);
    let body = new_passkey(
        &new,
        &made(&challenge, "webauthn.create", ORIGIN),
        &B64URL.encode(new.spki()),
    );
    assert_eq!(
        add_typing(&keys, &l, &body, &new.cred_id(), common::SHOWN),
        204
    );
    assert_eq!(tab.next(), steward_wire::Event::Passkeys { v: 1, count: 2 });
    keys.keys.lock().unwrap().clear();
    place.passkeys_changed();
    assert_eq!(tab.next(), steward_wire::Event::Passkeys { v: 1, count: 0 });
}

/// Removing the passkeys takes back what they paired: an open tab no longer answers yes.
#[test]
fn a_tab_paired_by_a_removed_passkey_is_not_paired_any_more() {
    let (clock, place, passkey, keys) = page();
    let tab = TabKey(key(1));
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &tab), 204);
    assert!(paired(&l, HOST));
    keys.keys.lock().unwrap().clear();
    place.passkeys_changed();
    assert!(!paired(&l, HOST));
    let req = request(CLICK, &clock, 77);
    let asking = ask(&place, &req);
    let _ = link(&place);
    assert_eq!(
        yes(&l, HOST, &req.hash(), &tab, &req.hash()).body,
        "\"unknown\""
    );
    assert!(matches!(
        asking.join().unwrap(),
        Ok(Answer::No { words: None })
    ));
}

/// The order the page follows (D154): the passkey's request waits while the Mac shows its code, and the code the
/// person types into the page arrives during that wait. A page that offers the code field only after that request
/// comes back can never add a passkey.
#[test]
fn the_code_is_typed_while_the_mac_question_waits() {
    let (_, place, _, keys) = page();
    let (answer, answered) = std::sync::mpsc::channel();
    *keys.answer_after.lock().unwrap() = Some(answered);
    let new = Authenticator::new(8);
    let l = place.link().unwrap();
    let challenge = passkey_start(&l);
    let body = new_passkey(
        &new,
        &made(&challenge, "webauthn.create", ORIGIN),
        &B64URL.encode(new.spki()),
    );
    let adding = {
        let l = l.clone();
        std::thread::spawn(move || post(&l, HOST, "/v1/passkey", &body).code)
    };
    let since = std::time::Instant::now();
    while keys.added.lock().unwrap().is_empty() {
        assert!(since.elapsed().as_secs() < 10, "the Mac was never asked");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !adding.is_finished(),
        "the request did not wait for the Mac"
    );
    assert_eq!(
        common::type_code(&l, HOST, &new.cred_id(), common::SHOWN),
        204
    );
    answer.send(()).unwrap();
    assert_eq!(adding.join().unwrap(), 204);
    assert_eq!(keys.keys.lock().unwrap().len(), 2);
}

/// The other order (D154): the person says yes at the Mac first, and types the code into the page after. The helper
/// waits for the code a while after the yes, so either order adds the passkey; a code that never comes adds nothing.
#[test]
fn the_code_may_come_after_the_yes_at_the_mac() {
    let (clock, place, _, keys) = page();
    let new = Authenticator::new(8);
    let l = place.link().unwrap();
    let challenge = passkey_start(&l);
    let body = new_passkey(
        &new,
        &made(&challenge, "webauthn.create", ORIGIN),
        &B64URL.encode(new.spki()),
    );
    let adding = {
        let (l, body) = (l.clone(), body.clone());
        std::thread::spawn(move || post(&l, HOST, "/v1/passkey", &body).code)
    };
    let since = std::time::Instant::now();
    while keys.added.lock().unwrap().is_empty() {
        assert!(since.elapsed().as_secs() < 10, "the Mac was never asked");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The yes is given already (the fake answers at once); the code comes later.
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !adding.is_finished(),
        "the helper did not wait for the code"
    );
    assert_eq!(
        common::type_code(&l, HOST, &new.cred_id(), common::SHOWN),
        204
    );
    assert_eq!(adding.join().unwrap(), 204);
    assert_eq!(keys.keys.lock().unwrap().len(), 2);

    // A code that never comes: once the wait is over, nothing is added.
    let other = Authenticator::new(9);
    let challenge = passkey_start(&l);
    let body = new_passkey(
        &other,
        &made(&challenge, "webauthn.create", ORIGIN),
        &B64URL.encode(other.spki()),
    );
    let adding = {
        let l = l.clone();
        std::thread::spawn(move || post(&l, HOST, "/v1/passkey", &body).code)
    };
    while keys.added.lock().unwrap().len() < 2 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    clock.advance(steward_web::CODE_SECONDS + 1);
    assert_eq!(adding.join().unwrap(), 403);
    assert_eq!(keys.keys.lock().unwrap().len(), 2);
}

/// A code left from an earlier try, where the person typed it and then said no, does not spoil the next one: the
/// next try clears it, and the person may say yes first and type its own code after.
#[test]
fn a_code_from_an_earlier_try_is_not_taken_for_the_next() {
    let (_, place, _, keys) = page();
    let l = place.link().unwrap();
    let new = Authenticator::new(6);
    let body = |c: &[u8]| {
        new_passkey(
            &new,
            &made(c, "webauthn.create", ORIGIN),
            &B64URL.encode(new.spki()),
        )
    };
    keys.person_says_no.store(true, Ordering::SeqCst);
    let challenge = passkey_start(&l);
    assert_eq!(post(&l, HOST, "/v1/passkey", &body(&challenge)).code, 403);
    assert_eq!(common::type_code(&l, HOST, "AAAA", "0000-0000"), 204);
    keys.person_says_no.store(false, Ordering::SeqCst);
    let challenge = passkey_start(&l);
    assert_eq!(
        add_typing(&keys, &l, &body(&challenge), &new.cred_id(), common::SHOWN),
        204
    );
}

/// The code counts for the passkey the person's tab made, not for another posted on the same link (D154): a program
/// that has the link and offers its own key first gets nothing from the code the person types.
#[test]
fn a_typed_code_counts_only_for_the_passkey_its_tab_made() {
    let (_, place, _, keys) = page();
    let l = place.link().unwrap();
    let theirs = Authenticator::new(4);
    let mine = Authenticator::new(5);
    let challenge = passkey_start(&l);
    let body = new_passkey(
        &theirs,
        &made(&challenge, "webauthn.create", ORIGIN),
        &B64URL.encode(theirs.spki()),
    );
    // The person types the Mac's code into their own tab, for their own passkey.
    assert_eq!(
        add_typing(&keys, &l, &body, &mine.cred_id(), common::SHOWN),
        403
    );
    assert_eq!(
        keys.keys.lock().unwrap().len(),
        1,
        "their passkey was not added"
    );
}

/// After the Mac slept, every link and pairing is gone (D156): a new link pairs again with the passkey.
#[test]
fn after_the_mac_slept_a_tab_pairs_again() {
    let (_, place, passkey, _) = page();
    let tab = TabKey(key(1));
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &tab), 204);
    place.slept();
    assert_eq!(place.port(), None);
    let again = place.open().unwrap();
    assert!(!paired(&again, HOST));
    assert_eq!(pair(&again, HOST, &passkey, &tab), 204);
}

/// Someone can see a question on the page only while a paired tab watches it (D158). Until then the core asks at the
/// Mac.
#[test]
fn the_page_is_present_only_while_a_paired_tab_watches() {
    use steward_core::plug::Approver as _;
    let (_, place, passkey, _) = page();
    assert!(!place.present(), "nobody watches");
    let l = place.link().unwrap();
    let mut watching = common::Stream::of(&l, HOST);
    let _hello = watching.next();
    assert!(!place.present(), "a tab watches, but it is not paired");
    assert_eq!(pair(&l, HOST, &passkey, &TabKey(key(1))), 204);
    assert!(place.present());
    drop(watching);
    let started = std::time::Instant::now();
    while place.present() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "a closed tab still counts"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Links are kept up to a limit while the server runs; asking for many never pushes out a paired tab's link.
#[test]
fn asking_for_many_links_never_pushes_out_a_paired_one() {
    let (_, place, passkey, _) = page();
    let mine = place.link().unwrap();
    assert_eq!(pair(&mine, HOST, &passkey, &TabKey(key(1))), 204);
    for _ in 0..100 {
        let _ = place.link().unwrap();
    }
    assert!(paired(&mine, HOST));
}

/// A reloaded tab has a new key: starting to pair on its link ends the old pairing, so the page does not count as
/// watched by a paired tab while that tab cannot say yes.
#[test]
fn starting_to_pair_again_ends_the_links_old_pairing() {
    use steward_core::plug::Approver as _;
    let (_, place, passkey, _) = page();
    let l = place.link().unwrap();
    assert_eq!(pair(&l, HOST, &passkey, &TabKey(key(1))), 204);
    let mut watching = common::Stream::of(&l, HOST);
    let _hello = watching.next();
    assert!(place.present());
    let _ = pair_start(&l, HOST, &TabKey(key(2)));
    assert!(!paired(&l, HOST));
    assert!(!place.present());
}

/// Asking for many links drops one no tab has opened before the person's, even while theirs is not paired yet.
#[test]
fn asking_for_many_links_never_pushes_out_one_a_tab_opened() {
    let (_, place, _, _) = page();
    let mine = place.link().unwrap();
    let _ = pair_start(&mine, HOST, &TabKey(key(1)));
    for _ in 0..100 {
        let _ = place.link().unwrap();
    }
    assert!(!paired(&mine, HOST), "still answers: the link is kept");
}

/// A question waiting on the page ends when the Mac sleeps: a tab paired after the wake never sees it.
#[test]
fn the_mac_sleeping_ends_a_question_waiting_on_the_page() {
    let (clock, place, _, _) = page();
    let req = request(CLICK, &clock, 90);
    let asking = ask(&place, &req);
    let _ = link(&place);
    place.slept();
    let started = std::time::Instant::now();
    while !asking.is_finished() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "the question outlived the sleep"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(matches!(
        asking.join().unwrap(),
        Ok(Answer::No { words: None })
    ));
}
