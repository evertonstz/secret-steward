//! Every question of the core reaches the page whole: the core's own sheet, field for field, with its colours.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{Stream, answer, ask, hex, link, place, request};
use steward_core::{
    plug::{Approver as _, AskError},
    question::Part,
    sheet::Sheet,
};
use steward_testkit::fakes::FakeClock;
use steward_web::asked;
use steward_wire::Event;

#[test]
fn every_example_question_becomes_the_cores_own_sheet() {
    let clock = FakeClock::at(1_000);
    for (i, (name, _)) in steward_core::asks::examples().into_iter().enumerate() {
        let req = request(name, &clock, u8::try_from(i).unwrap());
        let a = asked(&req).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            serde_json::to_value(&a.sheet).unwrap(),
            serde_json::to_value(Sheet::of(&req)).unwrap(),
            "{name}"
        );
        assert_eq!(a.id, hex(&req.hash()), "{name}");
        assert_eq!(a.expires, req.expires(), "{name}");
        let body = a.sheet.body.as_deref().unwrap_or("");
        let units = body.encode_utf16().count();
        assert!(
            a.colors.iter().all(|p| p.0 + p.1 <= units),
            "{name}: a colour outside the command"
        );
        assert_eq!(a.colors.is_empty(), body.is_empty(), "{name}: colours");
    }
}

#[test]
fn every_question_the_page_may_show_reaches_a_tab_whole() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let mut shown = 0;
    for (i, (name, q)) in steward_core::asks::examples().into_iter().enumerate() {
        let req = request(name, &clock, u8::try_from(i).unwrap());
        let takes_value = q.parts.iter().any(|p| matches!(p, Part::Value { .. }));
        if q.needs() > place.strongest() || takes_value {
            // Never offered by the core; refused all the same, and nothing waits.
            let before = place.port();
            assert!(
                matches!(place.ask(&req, 0), Err(AskError::Unavailable(_))),
                "{name}"
            );
            assert_eq!(place.port(), before, "{name}: the server started");
            assert_eq!(place.asking(), 0, "{name}");
            continue;
        }
        let asking = ask(&place, &req);
        let l = link(&place);
        let mut tab = Stream::of(&l, "localhost:8000");
        let Event::Hello { v: 1, questions } = tab.next() else {
            panic!("{name}: no hello")
        };
        assert_eq!(questions, [asked(&req).unwrap()], "{name}");
        let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&req.hash()));
        assert_eq!(
            answer(&l, "localhost:8000", &no).body,
            "\"taken\"",
            "{name}"
        );
        asking.join().unwrap().unwrap();
        shown += 1;
    }
    assert!(shown >= 4, "only {shown} questions were shown");
}

#[test]
fn a_tab_that_watches_gets_each_new_question_and_its_end() {
    let clock = FakeClock::at(1_000);
    let place = place(&clock);
    let first = request("describe", &clock, 1);
    let second = request("stop allowing", &clock, 2);
    let a = ask(&place, &first);
    let l = link(&place);
    let mut tab = Stream::of(&l, "localhost:8000");
    assert!(matches!(tab.next(), Event::Hello { questions, .. } if questions.len() == 1));
    let b = ask(&place, &second);
    let Event::Asked { question, .. } = tab.next() else {
        panic!("no asked")
    };
    assert_eq!(question, asked(&second).unwrap());
    let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&first.hash()));
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    let Event::Gone { id, why, .. } = tab.next() else {
        panic!("no gone")
    };
    assert_eq!(
        (id, why),
        (hex(&first.hash()), steward_wire::Gone::Answered)
    );
    a.join().unwrap().unwrap();
    let no = format!(r#"{{"v":1,"id":"{}","yes":false}}"#, hex(&second.hash()));
    assert_eq!(answer(&l, "localhost:8000", &no).body, "\"taken\"");
    b.join().unwrap().unwrap();
}
