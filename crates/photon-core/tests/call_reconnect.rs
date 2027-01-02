//! A call whose media transport loses the SFU reconnects in the running call, over the fakes:
//! the machine goes `Reconnecting`, the media session is rebuilt with our tracks and every frame
//! key, and the call is `Connected` again; when every attempt fails the call is `Failed`.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use std::time::Duration;

use photon_matrixrtc::keys::{CallKey, EVENT_TYPE, Recipient, key_content};
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::call_media::ResumeState;
use photon_platform::call_media::Resuming;
use photon_platform::call_media::SfuSilence;
use photon_platform::call_media::{ParticipantId, TrackKind};
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::{CallError, CallState};
use photon_core::call::status::CallDetail;

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: "@peer:example.test".to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn state(d: &CallDetail) -> CallState {
    d.call.state.clone()
}

/// A call that is connected, has both our tracks published and has the peer's key installed.
fn connected_call(harness: &FakeCallHarness) -> Call {
    let call = Call::connected(harness);
    assert!(call.run_until(|d| d.call.participants == 1));
    let sender = peer();
    let content = key_content(
        ROOM,
        &Recipient::new(&sender.user_id, &sender.device_id),
        3,
        &CallKey::from_bytes(vec![0x42; 16]),
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: sender.user_id,
        device_id: sender.device_id,
        content,
    }));
    assert!(wait_for(|| harness.frame_keys().len() == 2));
    call
}

#[test]
fn a_first_join_that_finds_no_network_is_tried_again() {
    let harness = FakeCallHarness::new(vec![peer()]);
    harness.refuse_connects(2);
    let call = connected_call(&harness);
    assert_eq!(harness.connects(), 1, "the two before it were refused");
    assert!(call.run_until(|_| !harness.published().is_empty()));
}

#[test]
fn an_sfu_that_stays_silent_is_connected_to_anew() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);

    harness.silence_sfu(SfuSilence {
        media: Duration::from_secs(20),
        ..SfuSilence::default()
    });

    assert!(
        call.run_until(|d| harness.connects() == 2 && state(d) == CallState::Connected),
        "the call should be connected again on a second media session"
    );
}

fn resumable(harness: &FakeCallHarness, state: ResumeState) {
    harness.set_resuming(Resuming { state, done: 0 });
}

#[test]
fn a_connection_in_trouble_is_resumed_before_a_new_one_is_made() {
    let harness = FakeCallHarness::new(vec![peer()]);
    resumable(&harness, ResumeState::Ready);
    let call = connected_call(&harness);

    harness.silence_sfu(SfuSilence {
        media: Duration::from_secs(5),
        ..SfuSilence::default()
    });
    assert!(call.run_until(
        |d| harness.resumes() == 1 && matches!(state(d), CallState::Reconnecting { .. })
    ));
    assert_eq!(harness.connects(), 1);

    resumable(&harness, ResumeState::Refused);
    assert!(
        call.run_until(|d| harness.connects() == 2 && state(d) == CallState::Connected),
        "a session the SFU does not take back is replaced"
    );
}

#[test]
fn a_call_whose_media_comes_back_is_shown_as_connected_again() {
    let harness = FakeCallHarness::new(vec![peer()]);
    resumable(&harness, ResumeState::Ready);
    let call = connected_call(&harness);

    harness.silence_sfu(SfuSilence {
        media: Duration::from_secs(5),
        ..SfuSilence::default()
    });
    assert!(call.run_until(|d| matches!(state(d), CallState::Reconnecting { .. })));
    harness.silence_sfu(SfuSilence::default());
    assert!(call.run_until(|d| state(d) == CallState::Connected));
    assert_eq!(harness.connects(), 1);
}

#[test]
fn a_network_change_resumes_the_call_where_the_transport_can() {
    let harness = FakeCallHarness::new(vec![peer()]);
    resumable(&harness, ResumeState::Ready);
    let call = connected_call(&harness);

    call.send(CallControlRequest::NetworkChanged);

    assert!(call.run_until(|_| harness.resumes() == 1));
    assert_eq!(harness.connects(), 1);
}

#[test]
fn a_lost_transport_reconnects_with_tracks_republished_and_keys_reinstalled() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);
    assert_eq!(harness.connects(), 1);
    let before = harness.frame_keys();
    let published_before = harness.published().len();

    harness.drop_transport();

    assert!(
        call.run_until(|d| harness.connects() == 2 && state(d) == CallState::Connected),
        "the call should be connected again on a second media session"
    );
    // A quick reconnect never leaves Connected, and the second connect is counted before the
    // tracks and keys go out on it.
    assert!(
        wait_for(|| harness.published().len() >= published_before * 2
            && harness.frame_keys().len() >= before.len() * 2),
        "the tracks and keys should go out again on the new session"
    );
    let published = harness.published();
    assert_eq!(published.len(), published_before * 2);
    assert_eq!(
        published[published_before..],
        published[..published_before],
        "the same tracks go out again"
    );
    assert!(published.contains(&TrackKind::Camera));
    let after = harness.frame_keys();
    assert_eq!(
        after.len(),
        before.len() * 2,
        "every key is installed again"
    );
    for key in &before {
        assert!(
            after[before.len()..].contains(key),
            "a key was not reinstalled"
        );
    }
    assert!(
        call.run_until(|d| d.call.participants == 1),
        "the remote tracks are subscribed again"
    );
}

#[test]
fn a_reconnect_that_fails_is_retried_after_a_back_off() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);

    harness.refuse_connects(2);
    harness.drop_transport();

    assert!(call.run_until(|d| matches!(state(d), CallState::Reconnecting { .. })));
    assert!(
        call.run_until(|d| harness.connects() == 2 && state(d) == CallState::Connected),
        "the third attempt connects"
    );
}

#[test]
fn tracks_survive_a_failed_attempt_and_go_out_on_the_attempt_that_connects() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);
    let published_before = harness.published().len();

    harness.refuse_connects(1);
    harness.drop_transport();

    // The fake counts a connect when it starts, and the retry publishes later on the call task,
    // while the call can still show the first session's Connected. So the end state is awaited
    // whole: the second session connected and everything published again.
    assert!(
        call.run_until(|d| harness.connects() == 2
            && state(d) == CallState::Connected
            && harness.published().len() == published_before * 2),
        "the retry connects and publishes what the first attempt had to give up"
    );
}

#[test]
fn a_call_whose_attempts_all_fail_ends_failed() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);

    harness.refuse_connects(100);
    harness.drop_transport();

    assert!(call.run_until(|d| matches!(
        state(d),
        CallState::Failed(CallError::ReconnectGaveUp { attempts: 3 })
    )));
}

#[test]
fn a_network_change_reconnects_a_connected_call_at_once() {
    // After a Wi-Fi or VPN switch the transport looks alive but carries nothing; the call
    // does not wait for it to notice.
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);
    let published_before = harness.published().len();

    call.send(CallControlRequest::NetworkChanged);

    // As above: Connected and the connect count arrive before the republish does.
    assert!(
        call.run_until(|d| harness.connects() == 2
            && state(d) == CallState::Connected
            && harness.published().len() == published_before * 2),
        "the call should be on a second media session with its tracks published again"
    );
}

#[test]
fn a_call_that_gave_up_reconnects_when_the_network_comes_back() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);

    harness.refuse_connects(3);
    harness.drop_transport();
    assert!(call.run_until(|d| matches!(
        state(d),
        CallState::Failed(CallError::ReconnectGaveUp { attempts: 3 })
    )));

    call.send(CallControlRequest::NetworkChanged);

    assert!(
        call.run_until(|d| harness.connects() == 2 && state(d) == CallState::Connected),
        "the network coming back should bring the call back"
    );
}

/// An SFU that restarts, or a network blip, can bring Photon back before a peer is on the SFU
/// again. Their resubscribe is refused then; once they are back they must get their tiles
/// again, not stay heard (their membership and keys are unchanged) but unseen.
#[test]
fn a_peer_not_back_on_the_sfu_when_the_call_reconnects_is_subscribed_once_they_are() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = connected_call(&harness);
    let attempts = || {
        harness
            .subscribed()
            .iter()
            .filter(|(who, _)| *who == peer())
            .count()
    };
    let before = attempts();

    harness.restart_sfu_without(vec![peer()]);
    assert!(
        call.run_until(|d| harness.connects() == 2
            && state(d) == CallState::Connected
            && attempts() > before),
        "the call reconnects and tries the peer's tracks again"
    );
    assert!(call.run_until(|d| d.call.participants == 0));

    harness.set_off_sfu(Vec::new());
    assert!(
        call.run_until(|d| d.call.participants == 1),
        "the peer back on the SFU has no tracks; subscribe attempts: {:?}",
        harness.subscribed()
    );
}
