//! A stream that is paused because it kept crashing the decoder is named on the call's view
//! model, and a retry reaches the media (spec 010).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use photon_api::calls::UnsupportedTrack;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::vm_of;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::TrackKind;

fn paused(user: &str) -> PausedMedia {
    PausedMedia {
        participant: ParticipantId {
            user_id: user.to_owned(),
            device_id: "PEER".to_owned(),
        },
        track: TrackKind::Camera,
        can_retry: true,
    }
}

#[test]
fn a_paused_camera_is_shown_until_it_is_retried() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let (sam, alex) = (paused("@sam:example.test"), paused("@alex:example.test"));
    harness.set_participants(vec![sam.participant.clone(), alex.participant.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    assert!(vm_of(&call.detail()).paused.is_empty());

    harness.set_paused(vec![sam, alex]);
    assert!(
        call.run_until(|d| vm_of(d).paused.len() == 2),
        "the paused cameras never reached the view model"
    );
    let vm = vm_of(&call.detail());
    let shown = &vm.paused[0];
    assert_eq!(shown.user.as_str(), "@sam:example.test");
    assert_eq!(shown.track, UnsupportedTrack::Camera);
    assert!(shown.can_retry);
    assert!(shown.notice.starts_with("Paused: this camera"));

    call.send(CallControlRequest::RetryPaused {
        user_id: "@sam:example.test".to_owned(),
        track: TrackKind::Camera,
    });
    assert!(
        call.run_until(|d| vm_of(d).paused.len() == 1),
        "the retry never reached the media"
    );
    assert_eq!(
        vm_of(&call.detail()).paused[0].user.as_str(),
        "@alex:example.test"
    );
}
