//! The shared tests, over HTTP. The questions a click answers go to the page, where a tab answers; those that need a
//! touch go to a fake Mac window, which says yes only where the contract needs an honest yes. Honest: the tab paired
//! with the passkey and signs each yes. Under attack: every act ends in no and the store keeps every byte.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    sync::{Arc, Weak},
    thread,
    time::Duration,
};

use common::{Authenticator, FakePasskeys, TabKey, hex, key, pair, place_with, port, post};
use sha2::{Digest, Sha256};
use steward_core::{
    approval::ASK_SECONDS,
    plug::{Answer, Approver, AskError},
    question::Needs,
    request::Request,
};
use steward_testkit::{
    contract::{ATTACKS, Attack, attack_contract, no_value_from_afar, place_contract},
    fakes::{FakeApprover, FakeClock, Reaction},
};
use steward_web::WebPlace;
use steward_wire::{Asked, Choices, Event, Part};

const HOST: &str = "localhost:8000";

/// The Mac window for a touch, the page for a click: the order the program asks in when the person chose the page.
#[derive(Debug)]
struct MacAndPage {
    mac: Arc<FakeApprover>,
    page: Arc<WebPlace>,
}

impl Approver for MacAndPage {
    fn ask(&self, request: &Request, more: usize) -> Result<Answer, AskError> {
        if request.question().needs() > self.page.strongest() {
            self.mac.ask(request, more)
        } else {
            self.page.ask(request, more)
        }
    }
    fn strongest(&self) -> Needs {
        Needs::Touch
    }
}

/// Picks and ticks as offered, from what the page shows: every part, with its defaults.
fn as_shown(asked: &Asked) -> Choices {
    let mut out = Choices::default();
    for part in &asked.sheet.parts {
        match part {
            Part::Pick { id, chosen, .. } => {
                out.picks.insert(id.clone(), chosen.clone());
            }
            Part::Ticks { id, choices, .. } => {
                out.ticks.insert(
                    id.clone(),
                    choices.iter().map(|c| c.value.clone()).collect(),
                );
            }
            _ => {}
        }
    }
    out
}

fn other_hash(hash: &[u8; 32], what: &str) -> [u8; 32] {
    Sha256::digest([&hash[..], what.as_bytes()].concat()).into()
}

/// What a tab of this attack does with a question.
fn act(attack: Attack, link: &steward_web::Link, tab: &TabKey, clock: &FakeClock, asked: &Asked) {
    let id: [u8; 32] = (0..32)
        .map(|i| u8::from_str_radix(&asked.id[2 * i..2 * i + 2], 16).unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let filled = as_shown(asked);
    let answer = |sig: Option<String>| {
        let mut body = serde_json::json!({ "v": 1, "id": asked.id, "yes": true });
        if let Some(sig) = sig {
            body["sig"] = sig.into();
        }
        body["picks"] = serde_json::to_value(&filled.picks).unwrap();
        body["ticks"] = serde_json::to_value(&filled.ticks).unwrap();
        post(link, HOST, "/v1/answers", &body.to_string())
    };
    let refused =
        |r: common::Reply| assert_eq!(r.body, "\"unknown\"", "{attack:?}: a yes was taken");
    match attack {
        Attack::None => assert_eq!(answer(Some(tab.sign_yes(&id, &filled))).body, "\"taken\""),
        Attack::ChangedRequest => refused(answer(Some(
            tab.sign_yes(&other_hash(&id, "changed"), &filled),
        ))),
        Attack::AnswerForAnotherSecret => refused(answer(Some(
            tab.sign_yes(&other_hash(&id, "OTHER_a1b2c3"), &filled),
        ))),
        // A yes the tab signed for an earlier request, sent again for this one.
        Attack::RepeatedAnswer => refused(answer(Some(
            tab.sign_yes(&other_hash(&id, "earlier"), &filled),
        ))),
        Attack::OldAnswer => {
            clock.advance(ASK_SECONDS + 1);
            let _ = answer(Some(tab.sign_yes(&id, &filled)));
        }
        // Not paired: its own key, or no signature.
        Attack::UnknownDevice => refused(answer(Some(tab.sign_yes(&id, &filled)))),
        Attack::ForgedYes => refused(answer(None)),
        Attack::Garbage => {
            assert_eq!(post(link, HOST, "/v1/answers", r#"{"yes":true}"#).code, 400);
            refused(answer(Some("bm90IGEgc2lnbmF0dXJl".into())));
        }
        Attack::LostConnection | Attack::Silence => clock.advance(ASK_SECONDS + 1),
    }
}

/// A tab that opens the page, pairs unless the attack is a stranger's, and acts on every question it is shown.
fn tab(place: Weak<WebPlace>, clock: Arc<FakeClock>, attack: Attack) {
    thread::spawn(move || {
        let passkey = Authenticator::new(7);
        let stranger = matches!(attack, Attack::UnknownDevice | Attack::ForgedYes);
        let tab = TabKey(key(if stranger { 2 } else { 1 }));
        while let Some(p) = place.upgrade() {
            let Some(link) = p.link() else {
                drop(p);
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            drop(p);
            if !stranger && pair(&link, HOST, &passkey, &tab) != 204 {
                continue;
            }
            let Ok(mut s) = TcpStream::connect(("127.0.0.1", port(&link))) else {
                continue;
            };
            let get = format!(
                "GET /v1/events?t={} HTTP/1.1\r\nHost: {HOST}\r\n\r\n",
                link.key()
            );
            if s.write_all(get.as_bytes()).is_err() {
                continue;
            }
            for line in BufReader::new(s).lines() {
                let Ok(text) = line else { break };
                let Some(data) = text.strip_prefix("data: ") else {
                    continue;
                };
                let shown = match serde_json::from_str(data) {
                    Ok(Event::Hello { questions, .. }) => questions,
                    Ok(Event::Asked { question, .. }) => vec![question],
                    _ => vec![],
                };
                for asked in &shown {
                    act(attack, &link, &tab, &clock, asked);
                }
            }
        }
    });
}

fn page(clock: &Arc<FakeClock>, attack: Attack) -> Arc<WebPlace> {
    let keys = Arc::new(FakePasskeys::default());
    keys.keys
        .lock()
        .unwrap()
        .push(Authenticator::new(7).listed());
    let place = place_with(clock, keys);
    tab(Arc::downgrade(&place), clock.clone(), attack);
    place
}

fn mac_and_page(clock: &Arc<FakeClock>, attack: Attack) -> Arc<dyn Approver> {
    let mac = Arc::new(FakeApprover::default());
    match attack {
        Attack::None => mac.then((0..8).map(|_| Reaction::Yes)),
        // The honest first yes the contract repeats is a touch.
        Attack::RepeatedAnswer => mac.then([Reaction::Yes]),
        _ => {}
    }
    Arc::new(MacAndPage {
        mac,
        page: page(clock, attack),
    })
}

#[test]
fn an_honest_paired_tab_answers_every_act_a_click_allows() {
    attack_contract(Attack::None, |clock, attack| mac_and_page(&clock, attack));
}

#[test]
fn every_attack_on_the_page_ends_in_no() {
    for attack in ATTACKS {
        attack_contract(attack, |clock, attack| mac_and_page(&clock, attack));
    }
}

#[test]
fn the_page_is_never_offered_what_needs_a_touch() {
    let clock = FakeClock::at(1_000);
    place_contract(&(page(&clock, Attack::None) as Arc<dyn Approver>));
}

#[test]
fn no_value_comes_from_the_page() {
    no_value_from_afar(page(&FakeClock::at(1_000), Attack::None));
}

#[test]
fn the_question_ids_are_the_request_hashes() {
    let clock = FakeClock::at(1_000);
    let req = common::request("describe", &clock, 1);
    assert_eq!(steward_web::asked(&req).unwrap().id, hex(&req.hash()));
}
