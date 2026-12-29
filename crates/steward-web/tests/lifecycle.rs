//! When the server runs: from `/secret page` or a question, while a tab watches or a question waits, until idle.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::{
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};

use common::{Stream, answer, ask, hex, link, paired, place, port, request};
use steward_core::approval::IDLE_SECONDS;
use steward_testkit::fakes::FakeClock;

const CLICK: &str = "run, risky with an open secret";

fn stops(place: &steward_web::WebPlace) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if place.port().is_none() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn opening_the_page_starts_it_with_no_question_and_idle_stops_it() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    assert_eq!(place.port(), None);
    let l = place.open().unwrap();
    assert!(l.url().starts_with("http://localhost:"), "{}", l.url());
    assert!(l.url().contains("/#t="));
    assert_eq!(place.port(), Some(port(&l)));
    assert!(!paired(&l, "localhost:8000"));
    thread::sleep(Duration::from_millis(400));
    assert_eq!(place.port(), Some(port(&l)), "stopped before it was idle");
    clock.advance(IDLE_SECONDS + 1);
    assert!(stops(&place), "an idle page kept running");
    assert!(place.link().is_none());
    thread::sleep(Duration::from_millis(300));
    assert!(TcpStream::connect(("127.0.0.1", port(&l))).is_err());
}

#[test]
fn a_watching_tab_keeps_the_page_and_its_link_between_questions() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let l = place.open().unwrap();
    let mut tab = Stream::of(&l, "localhost:8000");
    assert!(
        matches!(tab.next(), steward_wire::Event::Hello { questions, .. } if questions.is_empty())
    );
    clock.advance(IDLE_SECONDS + 1);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(place.port(), Some(port(&l)), "a watching tab is activity");
    for nonce in 1..=2 {
        let req = request(CLICK, &clock, nonce);
        let asking = ask(&place, &req);
        let steward_wire::Event::Asked { question, .. } = tab.next() else {
            panic!("no question")
        };
        assert_eq!(question.id, hex(&req.hash()));
        let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, question.id);
        // The same link, for the second question too.
        assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
        asking.join().unwrap().unwrap();
        let _gone = tab.next();
    }
}

#[test]
fn a_question_starts_the_page_and_it_stays_until_idle() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let req = request(CLICK, &clock, 3);
    let asking = ask(&place, &req);
    let l = link(&place);
    let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash()));
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    asking.join().unwrap().unwrap();
    thread::sleep(Duration::from_millis(400));
    assert_eq!(place.port(), Some(port(&l)));
    clock.advance(IDLE_SECONDS + 1);
    assert!(stops(&place));
}
