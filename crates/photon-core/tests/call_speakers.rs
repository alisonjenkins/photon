//! Who is speaking reaches the front end: the media's active speakers land in the call's
//! [`Speaking`] report while connected, follow changes, and clear when the call ends.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use elementium_platform::call_media::ParticipantId;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::members::Speaking;
use photon_core::call::owner::fake::FakeCallHarness;

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: "@peer:example.test".to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

#[test]
fn speakers_reach_the_app_follow_changes_and_clear_on_leave() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert_eq!(call.detail().speaking, Speaking::default());

    harness.set_speakers(vec![peer()]);
    assert!(
        call.run_until(|d| d.speaking.user_is_speaking("@peer:example.test")),
        "the peer never showed as speaking"
    );

    harness.set_speakers(vec![harness.own()]);
    assert!(
        call.run_until(|d| {
            d.speaking.user_is_speaking(&harness.own().user_id)
                && !d.speaking.user_is_speaking("@peer:example.test")
        }),
        "speaking did not move to this device: {:?}",
        call.detail().speaking
    );

    call.send(CallControlRequest::Leave);
    assert!(
        call.run_until(|d| d.speaking.participants().is_empty()),
        "speakers stayed after leaving: {:?}",
        call.detail().speaking
    );
}
