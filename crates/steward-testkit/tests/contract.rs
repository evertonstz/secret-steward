//! The shared tests, pointed at the fakes: they must hold here before a real plug is judged by them.

use std::sync::Arc;

use steward_core::{plug::Approver, question::Needs};
use steward_testkit::{
    contract::{every_question_is_attacked, lock_contract, place_contract, transport_contract},
    fakes::{FakeApprover, FakeLock, Reaction, proof},
};

#[test]
fn the_fake_lock_passes() {
    for id in ["mac", "passkey"] {
        lock_contract(&FakeLock::new(id), Some(&|r| proof(id, &r.hash())));
    }
}

#[test]
fn every_attack_on_the_way_is_a_no() {
    transport_contract(|wire| wire);
}

#[test]
fn no_question_is_left_out_of_the_attacks() {
    every_question_is_attacked();
}

#[test]
fn a_place_that_can_only_click_is_not_asked_for_more() {
    let page = FakeApprover {
        strongest: Needs::Click,
        ..FakeApprover::default()
    };
    page.then((0..20).map(|_| Reaction::Yes));
    let page: Arc<dyn Approver> = Arc::new(page);
    place_contract(&page);
}
