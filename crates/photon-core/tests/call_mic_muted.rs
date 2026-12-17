//! Whoever mutes their microphone shows as muted, and unmuting clears it: another person as
//! the media reports them, this device from its own mute control.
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
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;

fn peer(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "PEER".to_owned(),
    }
}

fn muted(d: &CallDetail, user: &str) -> bool {
    d.mic_muted.user_is_muted(user)
}

#[test]
fn someone_who_mutes_shows_muted_until_they_unmute() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let (alex, sam) = (peer("@alex:example.test"), peer("@sam:example.test"));

    harness.set_participants(vec![alex.clone(), sam.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    assert!(!muted(&call.detail(), &alex.user_id));
    assert!(!muted(&call.detail(), &sam.user_id));

    harness.set_microphones_off(vec![sam.clone()]);
    assert!(
        call.run_until(|d| muted(d, &sam.user_id)),
        "sam muted and never showed as muted"
    );
    assert!(!muted(&call.detail(), &alex.user_id), "only sam muted");

    harness.set_microphones_off(Vec::new());
    assert!(
        call.run_until(|d| !muted(d, &sam.user_id)),
        "sam unmuted and still showed as muted"
    );
}

#[test]
fn this_device_shows_muted_from_its_own_mute_control() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let own = harness.own().user_id;
    assert!(
        !muted(&call.detail(), &own),
        "the call joins with the microphone on"
    );

    call.send(CallControlRequest::SetMuted(true));
    assert!(call.run_until(|d| muted(d, &own)));

    call.send(CallControlRequest::SetMuted(false));
    assert!(call.run_until(|d| !muted(d, &own)));
}
