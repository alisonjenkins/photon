//! A locked call over the fakes: who gets this device's key, and who waits (spec 021 B27).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, wait_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::door::DoorChange;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_matrixrtc::call_lock::CallLock;
use photon_platform::call_media::ParticipantId;
use serde_json::Value;

const AMY: &str = "@amy:example.test";
const BOB: &str = "@bob:example.test";

fn device(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEVICE".to_owned(),
    }
}

/// The keys `harness` sent to `user`: index and key, as sent.
fn keys_to(harness: &FakeCallHarness, user: &str) -> Vec<Value> {
    harness
        .sent()
        .into_iter()
        .filter(|message| {
            message.user_id == user && message.event_type.ends_with("encryption_keys")
        })
        .filter_map(|message| message.content.get("keys").cloned())
        .collect()
}

/// In a locked call with Amy; Bob came after.
fn bob_waits(harness: &FakeCallHarness) -> Call {
    let call = Call::connected(harness);
    assert!(call.run_until(|d| d.members.others == [device(AMY)]));
    assert!(wait_for(|| !keys_to(harness, AMY).is_empty()));
    call.send(CallControlRequest::ChangeDoor(DoorChange::Lock));
    assert!(call.run_until(|d| d.door.locked));
    harness.set_participants(vec![device(AMY), device(BOB)]);
    assert!(call.run_until(|d| d.door.waiting == [BOB]));
    call
}

#[test]
fn someone_who_waits_gets_no_key_and_is_not_in_the_call() {
    let harness = FakeCallHarness::new(vec![device(AMY)]);
    let call = bob_waits(&harness);
    assert_eq!(call.detail().members.others, [device(AMY)]);
    assert!(!call.detail().door.held_out);
    assert!(keys_to(&harness, BOB).is_empty(), "the key went to Bob");
}

#[test]
fn someone_let_in_gets_a_new_key_and_never_the_one_from_before() {
    let harness = FakeCallHarness::new(vec![device(AMY)]);
    let call = bob_waits(&harness);
    let before = keys_to(&harness, AMY);
    call.send(CallControlRequest::ChangeDoor(DoorChange::LetIn(BOB.to_owned())));
    assert!(call.run_until(|d| d.door.waiting.is_empty() && d.members.others.len() == 2));
    assert!(call.detail().door.locked, "letting Bob in opened the call");
    assert!(wait_for(|| !keys_to(&harness, BOB).is_empty()));
    let theirs = keys_to(&harness, BOB);
    assert!(theirs.iter().all(|key| !before.contains(key)), "an old key");
    assert!(wait_for(|| keys_to(&harness, AMY).ends_with(&theirs)));
}

#[test]
fn opening_the_call_lets_everybody_in() {
    let harness = FakeCallHarness::new(vec![device(AMY)]);
    let call = bob_waits(&harness);
    call.send(CallControlRequest::ChangeDoor(DoorChange::Unlock));
    assert!(call.run_until(|d| !d.door.locked && d.members.others.len() == 2));
    assert!(wait_for(|| !keys_to(&harness, BOB).is_empty()));
}

#[test]
fn a_user_who_waits_gives_nobody_a_key_until_they_are_let_in() {
    let harness = FakeCallHarness::new(vec![device(AMY)]);
    let own = harness.own().user_id;
    let lock = |admitted: &[&str]| {
        let admitted = admitted.iter().map(|user| (*user).to_owned()).collect();
        Some(CallLock::new(admitted, [1].into()))
    };
    harness.set_call_lock(lock(&[AMY]));
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.door.held_out));
    assert!(call.detail().members.others.is_empty());
    assert!(harness.sent().is_empty(), "something went out");

    harness.set_call_lock(lock(&[AMY, &own]));
    assert!(call.run_until(|d| !d.door.held_out && d.members.others == [device(AMY)]));
    assert!(wait_for(|| !keys_to(&harness, AMY).is_empty()));
}

#[test]
fn a_change_the_homeserver_refuses_is_told_and_changes_nothing() {
    let harness = FakeCallHarness::new(vec![device(AMY)]);
    let call = Call::connected(&harness);
    harness.refuse_lock();
    call.send(CallControlRequest::ChangeDoor(DoorChange::Lock));
    assert!(call.run_until(|d| d.door.refused));
    assert!(!call.detail().door.locked);
    call.send(CallControlRequest::ChangeDoor(DoorChange::Lock));
    assert!(call.run_until(|d| d.door.locked && !d.door.refused));
}
