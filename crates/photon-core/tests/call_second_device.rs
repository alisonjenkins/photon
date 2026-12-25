//! Joining from a second device, in the running call over the fakes: it joins silent, so the
//! two do not echo in one room (spec 021 B29).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use std::time::Duration;

use call_harness::{Call, run_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::ParticipantId;

fn device(user: &str, id: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: id.to_owned(),
    }
}

/// The user's other device.
fn phone(harness: &FakeCallHarness) -> ParticipantId {
    device(&harness.own().user_id, "PHONE")
}

fn amy() -> ParticipantId {
    device("@amy:example.test", "AMY")
}

#[test]
fn the_second_device_joins_silent_until_it_is_told_to_be_heard() {
    let harness = FakeCallHarness::new(Vec::new());
    harness.set_participants(vec![amy(), phone(&harness)]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.second_device && d.controls.deafened));
    assert!(!call.detail().controls.microphone_live);

    call.send(CallControlRequest::SetDeafened(false));
    assert!(call.run_until(|d| d.controls.microphone_live && !d.controls.deafened));
    assert!(!call.detail().second_device);
    // Deafening by hand is no longer about the other device.
    call.send(CallControlRequest::SetDeafened(true));
    assert!(call.run_until(|d| d.controls.deafened));
    assert!(!call.detail().second_device);
}

#[test]
fn the_other_device_leaving_ends_the_reason_and_opens_no_microphone() {
    let harness = FakeCallHarness::new(Vec::new());
    harness.set_participants(vec![amy(), phone(&harness)]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.second_device));
    harness.set_participants(vec![amy()]);
    assert!(call.run_until(|d| !d.second_device));
    assert!(call.detail().controls.deafened);
    assert!(!call.detail().controls.microphone_live);
}

#[test]
fn a_device_that_was_in_the_call_first_stays_as_it_is() {
    let harness = FakeCallHarness::new(vec![amy()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 1));
    run_for(Duration::from_secs(4));
    harness.set_participants(vec![amy(), phone(&harness)]);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    assert!(!call.detail().controls.deafened && !call.detail().second_device);
}

#[test]
fn other_people_silence_nobody() {
    let harness = FakeCallHarness::new(vec![amy()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 1));
    assert!(call.detail().controls.microphone_live && !call.detail().second_device);
}
