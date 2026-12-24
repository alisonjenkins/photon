//! Media the call cannot show is named on the call's view model, once each, and goes when its
//! sender leaves (spec 017, T024).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use photon_platform::call_media::{
    ParticipantId, TrackKind, UnsupportedMedia, UnsupportedReason,
};
use photon_api::calls::UnsupportedTrack;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;
use photon_core::vm_of;
use std::time::Duration;

fn peer(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "PEER".to_owned(),
    }
}

fn h265(from: &ParticipantId, track: TrackKind) -> UnsupportedMedia {
    UnsupportedMedia {
        participant: from.clone(),
        track,
        reason: UnsupportedReason::Codec {
            codec: "H265".to_owned(),
        },
    }
}

fn notices(detail: &CallDetail) -> usize {
    vm_of(detail).unsupported.len()
}

#[test]
fn a_track_that_cannot_be_shown_is_named_once_on_the_view_model() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let sam = peer("@sam:example.test");
    harness.set_participants(vec![sam.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 1));

    harness.report_unsupported(h265(&sam, TrackKind::Screen));
    harness.report_unsupported(h265(&sam, TrackKind::Screen));
    assert!(
        call.run_until(|d| notices(d) == 1),
        "the report never reached the view model"
    );

    let vm = vm_of(&call.detail());
    let shown = &vm.unsupported[0];
    assert_eq!(shown.user.as_str(), "@sam:example.test");
    assert_eq!(shown.track, UnsupportedTrack::Screen);
    assert!(shown.notice.contains("H265"), "{}", shown.notice);
    assert_eq!(notices(&call.detail()), 1, "the same report shows once");
}

#[test]
fn a_notice_goes_when_its_sender_leaves() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let (sam, alex) = (peer("@sam:example.test"), peer("@alex:example.test"));
    harness.set_participants(vec![sam.clone(), alex.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    harness.report_unsupported(h265(&sam, TrackKind::Camera));
    harness.report_unsupported(h265(&alex, TrackKind::Camera));
    assert!(call.run_until(|d| notices(d) == 2));

    harness.set_participants(vec![alex]);
    assert!(
        call.run_until(|d| notices(d) == 1),
        "sam left and their notice stayed"
    );
    assert_eq!(
        vm_of(&call.detail()).unsupported[0].user.as_str(),
        "@alex:example.test"
    );
}

#[test]
fn a_report_reaches_the_view_model_on_the_next_media_poll_even_when_nothing_else_changed() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let sam = peer("@sam:example.test");
    harness.set_participants(vec![sam.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 1));
    // Let the call go quiet, so nothing else changes on the poll that finds the report.
    assert!(!call.run_until(|_| false));

    harness.report_unsupported(h265(&sam, TrackKind::Camera));
    let took = call
        .run_until_elapsed(|d| notices(d) == 1)
        .expect("the report never reached the view model");
    assert!(
        took <= Duration::from_millis(1_100),
        "a report waits for something else to change: {took:?}"
    );
}

#[test]
fn media_whose_key_has_not_come_is_said_until_it_opens() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let sam = peer("@sam:example.test");
    harness.set_participants(vec![sam.clone()]);
    assert!(call.run_until(|d| d.members.others.len() == 1));

    harness.set_locked_media(vec![
        (sam.clone(), TrackKind::Microphone),
        (sam, TrackKind::Camera),
    ]);
    assert!(
        call.run_until(|d| notices(d) == 1),
        "the missing key never reached the view model"
    );
    let vm = vm_of(&call.detail());
    assert_eq!(vm.unsupported[0].user.as_str(), "@sam:example.test");
    assert_eq!(
        &*vm.unsupported[0].notice,
        "Their video and sound are encrypted, and the key has not arrived yet."
    );

    harness.set_locked_media(Vec::new());
    assert!(
        call.run_until(|d| notices(d) == 0),
        "the key came and the notice stayed"
    );
}
