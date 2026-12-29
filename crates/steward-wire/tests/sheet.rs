//! A place reads the core's own sheet with these types. A field the core adds and the wire does not know is a refusal,
//! never a silent gap: what a place leaves out could be what matters.

use steward_core::{asks, request::Request, sheet::Sheet};

#[test]
fn every_question_of_the_core_reaches_a_place_whole() {
    for (name, question) in asks::examples() {
        let text = serde_json::json!({ "v": 2, "nonce": "00".repeat(16), "expires": 1, "question": question }).to_string();
        let request = Request::parse(&text).unwrap();
        let shown = serde_json::to_value(Sheet::of(&request)).unwrap();
        let read: Result<steward_wire::Sheet, _> = serde_json::from_value(shown.clone());
        assert!(read.is_ok(), "{name}: {:?}\n{shown}", read.err());
    }
}

#[test]
fn a_field_the_wire_does_not_know_is_refused() {
    let (_, question) = asks::examples().remove(0);
    let text =
        serde_json::json!({ "v": 2, "nonce": "00".repeat(16), "expires": 1, "question": question })
            .to_string();
    let mut shown = serde_json::to_value(Sheet::of(&Request::parse(&text).unwrap())).unwrap();
    shown["warning"] = "new".into();
    assert!(serde_json::from_value::<steward_wire::Sheet>(shown).is_err());
}
