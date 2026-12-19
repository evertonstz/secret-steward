//! The shared tests, pointed at the fakes: they must hold here before a real plug is judged by them.

use steward_testkit::{
    contract::{lock_contract, transport_contract},
    fakes::{FakeLock, proof},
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
