//! Remote playback reaches the media: a share is offered but not watched until chosen,
//! watching subscribes to it and lets its audio play, a share that ends is forgotten, and a
//! person's volume reaches the media as a gain.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use elementium_platform::call_media::{ParticipantId, TrackKind};
use elementium_platform::fake::PlaybackChange;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn screen_subscribes(harness: &FakeCallHarness) -> usize {
    harness
        .subscribed()
        .iter()
        .filter(|(who, track)| *who == peer() && *track == TrackKind::Screen)
        .count()
}

#[test]
fn a_share_is_offered_and_only_watched_once_chosen() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);

    harness.set_sharers(vec![peer()]);
    assert!(
        call.run_until(|d| d.remote.is_sharing(PEER)),
        "the peer's share was never offered"
    );
    assert!(!call.detail().remote.is_watching(PEER));
    assert_eq!(screen_subscribes(&harness), 0, "subscribed before watching");

    call.send(CallControlRequest::WatchShare {
        user_id: PEER.to_owned(),
        watched: true,
    });
    assert!(
        call.run_until(|d| d.remote.is_watching(PEER)),
        "watching never took"
    );
    assert_eq!(screen_subscribes(&harness), 1);
    assert!(
        harness
            .playback_changes()
            .contains(&PlaybackChange::ShareAudioHeard {
                user_id: PEER.to_owned(),
                heard: true,
            })
    );

    harness.set_sharers(Vec::new());
    assert!(
        call.run_until(|d| {
            let now = &d.remote;
            !now.is_sharing(PEER) && !now.is_watching(PEER)
        }),
        "an ended share stayed watched: {:?}",
        call.detail().remote
    );

    harness.set_sharers(vec![peer()]);
    assert!(call.run_until(|d| d.remote.is_sharing(PEER)));
    assert!(
        !call.detail().remote.is_watching(PEER),
        "a new share was watched without being chosen"
    );
}

#[test]
fn a_volume_reaches_the_media_as_a_gain() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);

    call.send(CallControlRequest::SetVolume {
        user_id: PEER.to_owned(),
        percent: 150,
    });
    assert!(
        call.run_until(|d| d.remote.volume(PEER) == 150),
        "the volume never showed: {:?}",
        call.detail().remote
    );
    assert!(
        harness
            .playback_changes()
            .contains(&PlaybackChange::Volume {
                user_id: PEER.to_owned(),
                gain: 1.5,
            })
    );
}

#[test]
fn a_share_volume_reaches_the_media_apart_from_the_voice() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);

    call.send(CallControlRequest::SetShareVolume {
        user_id: PEER.to_owned(),
        percent: 50,
    });
    assert!(
        call.run_until(|d| d.remote.share_volume(PEER) == 50),
        "the share volume never showed: {:?}",
        call.detail().remote
    );
    assert_eq!(call.detail().remote.volume(PEER), 100);
    let changes = harness.playback_changes();
    assert!(changes.contains(&PlaybackChange::ShareVolume {
        user_id: PEER.to_owned(),
        gain: 0.5,
    }));
    assert!(
        !changes
            .iter()
            .any(|change| matches!(change, PlaybackChange::Volume { .. })),
        "the voice volume changed too: {changes:?}"
    );
}
