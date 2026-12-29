//! What a tab's answer comes to in the core.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::{thread, time::Duration};

use std::sync::Arc;

use common::{
    Authenticator, FakePasskeys, Stream, TabKey, answer, ask, hex, key, link, pair, place,
    place_with, port, request,
};
use steward_core::{
    Code,
    approval::Desk,
    plug::{Answer, AskError, Clock as _},
};
use steward_testkit::{contract::example, fakes::FakeClock};

const CLICK: &str = "run, risky with an open secret";

#[test]
fn a_yes_from_a_tab_that_is_not_paired_ends_in_no() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let mut desk = Desk::default();
    let req = desk.issue(example(CLICK), [1; 16], clock.now()).unwrap();
    let asking = ask(&place, &req);
    let l = link(&place);
    let yes = format!(r#"{{"v":1,"id":"{}","yes":true}}"#, hex(&req.hash()));
    let r = answer(&l, "localhost:8000", &yes);
    assert_eq!((r.code, r.body.as_str()), (200, "\"unknown\""));
    let said = asking.join().unwrap();
    assert!(matches!(said, Ok(Answer::No { words: None })), "{said:?}");
    let fail = desk.check(&req, said, clock.now()).unwrap_err();
    assert_eq!(fail.code, Code::Declined);
}

/// Words reach Claude as the person's: a link alone says no without them, a paired tab's signed words count.
#[test]
fn a_no_keeps_its_words_only_when_a_paired_tab_signed_them() {
    const WORDS: &str = "use the read replica";
    // From a link that is not paired: the no counts, its words do not.
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let mut desk = Desk::default();
    let req = desk.issue(example(CLICK), [2; 16], clock.now()).unwrap();
    let asking = ask(&place, &req);
    let l = link(&place);
    let no = format!(
        r#"{{"v":1,"id":"{}","yes":false,"words":"{WORDS}"}}"#,
        hex(&req.hash())
    );
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    let said = asking.join().unwrap();
    assert!(matches!(said, Ok(Answer::No { words: None })), "{said:?}");

    // From a paired tab: unsigned or signed for other words, dropped; signed, kept.
    for (signed_words, kept) in [
        (None, false),
        (Some("other words"), false),
        (Some(WORDS), true),
    ] {
        let passkey = Authenticator::new(7);
        let passkeys = Arc::new(FakePasskeys::default());
        passkeys.keys.lock().unwrap().push(passkey.listed());
        let place = place_with(&clock, passkeys);
        let mut desk = Desk::default();
        let req = desk.issue(example(CLICK), [3; 16], clock.now()).unwrap();
        let asking = ask(&place, &req);
        let l = link(&place);
        let tab = TabKey(key(9));
        assert_eq!(pair(&l, "localhost:8000", &passkey, &tab), 204);
        let sig = signed_words.map(|w| tab.sign_words(&req.hash(), w));
        let no = match sig {
            Some(sig) => format!(
                r#"{{"v":1,"id":"{}","yes":false,"words":"{WORDS}","sig":"{sig}"}}"#,
                hex(&req.hash())
            ),
            None => format!(
                r#"{{"v":1,"id":"{}","yes":false,"words":"{WORDS}"}}"#,
                hex(&req.hash())
            ),
        };
        assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
        let said = asking.join().unwrap();
        let got = match &said {
            Ok(Answer::No { words }) => words.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            got.as_deref() == Some(WORDS),
            kept,
            "{signed_words:?}: {got:?}"
        );
        if kept {
            let fail = desk.check(&req, said, clock.now()).unwrap_err();
            assert!(fail.message.contains(WORDS), "{}", fail.message);
        }
    }
}

#[test]
fn blank_words_are_no_words() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 3);
    let asking = ask(&place, &req);
    let l = link(&place);
    let no = format!(
        r#"{{"v":1,"id":"{}","yes":false,"words":"  \n "}}"#,
        hex(&req.hash())
    );
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    assert!(matches!(
        asking.join().unwrap(),
        Ok(Answer::No { words: None })
    ));
}

#[test]
fn a_question_nobody_answers_ends_with_its_request() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 4);
    let asking = ask(&place, &req);
    let l = link(&place);
    let mut tab = Stream::of(&l, "localhost:8000");
    let _ = tab.next();
    clock.advance(req.expires() - clock.now() + 1);
    assert!(matches!(asking.join().unwrap(), Err(AskError::Timeout)));
    assert!(matches!(
        tab.next(),
        steward_wire::Event::Gone {
            why: steward_wire::Gone::Expired,
            ..
        }
    ));
    // The tab still watches: the server stays, and so does its link.
    thread::sleep(Duration::from_millis(500));
    assert_eq!(place.port(), Some(port(&l)));
}

#[test]
fn an_idle_page_gives_up() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 5);
    let asking = ask(&place, &req);
    let _ = link(&place);
    clock.advance(steward_core::approval::IDLE_SECONDS + 1);
    assert!(matches!(asking.join().unwrap(), Err(AskError::Timeout)));
}

#[test]
fn a_tab_that_watches_keeps_the_question_until_the_request_ends() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 6);
    let asking = ask(&place, &req);
    let l = link(&place);
    let mut tab = Stream::of(&l, "localhost:8000");
    let _ = tab.next();
    clock.advance(steward_core::approval::IDLE_SECONDS + 1);
    thread::sleep(Duration::from_millis(600));
    assert!(!asking.is_finished(), "an open tab is activity");
    let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash()));
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    asking.join().unwrap().unwrap();
}

#[test]
fn the_same_request_cannot_wait_twice() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 7);
    let asking = ask(&place, &req);
    let l = link(&place);
    assert!(matches!(
        steward_core::plug::Approver::ask(&*place, &req, 0),
        Err(AskError::Unavailable(_))
    ));
    let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash()));
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    asking.join().unwrap().unwrap();
}
