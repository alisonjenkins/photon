//! The call task over the platform fakes, driven through the core: a join reaches `Connected`
//! with a remote participant subscribed, leaving returns to `Idle`, muting and the members list
//! follow the call. No device or network is opened.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, run_for};

use std::time::Duration;

use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;

#[test]
fn a_join_request_connects_and_subscribes_to_the_remote_participant() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    let connected =
        call.run_until(|d| d.call.state == CallState::Connected && d.call.participants > 0);
    assert!(
        connected,
        "never connected with a participant: {:?}",
        call.detail().call
    );
    let detail = call.detail();
    assert_eq!(detail.call.room_id.as_deref(), Some(ROOM));
    assert_eq!(
        detail.call.participants, 1,
        "one peer, two tracks, counted once"
    );
    assert!(detail.controls.microphone_live && detail.controls.camera_live);
}

#[test]
fn leaving_ends_the_call_and_a_second_call_can_follow() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    call.send(CallControlRequest::Leave);
    assert!(
        call.run_until(|d| d.call.state == CallState::Idle),
        "{:?}",
        call.detail().call
    );
    assert!(!call.detail().controls.microphone_live);
    assert!(
        call.run_until(|_| call.shared.start(ROOM).is_ok()),
        "a second call could not start"
    );
    assert!(call.run_until(|d| d.call.state == CallState::Connected && d.call.participants == 1));
}

#[test]
fn muting_in_the_call_reaches_the_controls_status() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.controls.microphone_live));
    call.send(CallControlRequest::SetMuted(true));
    assert!(call.run_until(|d| !d.controls.microphone_live));
    assert_eq!(call.detail().call.state, CallState::Connected);
}

#[test]
fn a_second_join_while_in_a_call_is_ignored() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(call.shared.start("!other:example.test").is_err());
    run_for(Duration::from_millis(40));
    let status = call.detail().call;
    assert_eq!(status.room_id.as_deref(), Some(ROOM));
    assert_eq!(status.state, CallState::Connected);
}

#[test]
fn the_members_list_this_device_and_the_peer_and_empties_on_leave() {
    assert_eq!(CallShared::new().detail().1.members.lines().len(), 0);
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    let listed = call.run_until(|d| d.members.lines().len() == 2);
    assert!(listed, "members: {:?}", call.detail().members);
    let lines = call.detail().members.lines();
    assert!(lines[0].ends_with("(you)"), "{lines:?}");
    assert_eq!(lines[1], "@peer:example.test");

    call.send(CallControlRequest::Leave);
    assert!(
        call.run_until(|d| d.members.lines().is_empty()),
        "members stayed after leaving"
    );
}
