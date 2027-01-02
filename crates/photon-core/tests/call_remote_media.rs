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

use photon_api::calls::CamerasHeld;
use photon_api::frames::{FrameTarget, TileSight, VideoTrack};
use photon_platform::call_media::{CameraView, ParticipantId, TrackKind};
use photon_platform::fake::PlaybackChange;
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

/// Sound with no picture is a share of its own: offered, heard once chosen, and there is no
/// picture to subscribe to.
#[test]
fn a_share_of_sound_only_is_offered_and_heard_once_chosen() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);

    harness.set_sound_sharers(vec![peer()]);
    assert!(
        call.run_until(|d| d.remote.sound_only == [PEER]),
        "the peer's sound was never offered"
    );
    assert!(call.detail().remote.is_sharing(PEER));

    call.send(CallControlRequest::WatchShare {
        user_id: PEER.to_owned(),
        watched: true,
    });
    assert!(call.run_until(|d| d.remote.is_watching(PEER)));
    assert_eq!(screen_subscribes(&harness), 0);
    assert!(
        harness
            .playback_changes()
            .contains(&PlaybackChange::ShareAudioHeard {
                user_id: PEER.to_owned(),
                heard: true,
            })
    );

    harness.set_sharers(vec![peer()]);
    assert!(
        call.run_until(|d| d.remote.sound_only.is_empty()),
        "a picture joined the sound"
    );
    assert!(call.detail().remote.is_watching(PEER), "the share went on");

    harness.set_sharers(Vec::new());
    harness.set_sound_sharers(Vec::new());
    assert!(call.run_until(|d| !d.remote.is_sharing(PEER) && !d.remote.is_watching(PEER)));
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

/// Every answer the media was given to which cameras are needed.
fn camera_views(harness: &FakeCallHarness) -> Vec<Vec<(ParticipantId, CameraView)>> {
    harness
        .playback_changes()
        .into_iter()
        .filter_map(|change| match change {
            PlaybackChange::CameraViews(views) => Some(views),
            _ => None,
        })
        .collect()
}

fn camera_tile(user: &str, device: &str) -> FrameTarget {
    FrameTarget {
        user: photon_api::UserId::new(user),
        device: photon_api::DeviceId::new(device),
        track: VideoTrack::Camera,
    }
}

#[test]
fn low_bandwidth_holds_every_camera_back_until_it_is_turned_off() {
    let late = ParticipantId {
        user_id: "@late:example.test".to_owned(),
        device_id: "LATEDEVICE".to_owned(),
    };
    let hidden = |who: &ParticipantId| (who.clone(), CameraView::Hidden);
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| !d.tiles.is_empty()));

    call.shared.video_quality().set_low_bandwidth(true);
    assert!(call.run_until(|d| d.cameras_held == CamerasHeld::LowBandwidth && d.tiles.iter().all(|t| t.participant.is_none())));
    assert_eq!(camera_views(&harness), [vec![hidden(&peer())]]);

    harness.set_participants(vec![peer(), late.clone()]);
    assert!(
        call.run_until(|_| camera_views(&harness).last()
            == Some(&vec![hidden(&peer()), hidden(&late)])),
        "a joiner's camera was let through: {:?}",
        camera_views(&harness)
    );

    harness.restart_sfu_without(Vec::new());
    assert!(call.run_until(|_| camera_views(&harness).len() == 3), "forgotten on a reconnect");

    call.shared.video_quality().set_low_bandwidth(false);
    assert!(call.run_until(|d| d.cameras_held == CamerasHeld::No && d.tiles.iter().any(|t| t.participant.is_some())));
    assert_eq!(camera_views(&harness).last(), Some(&Vec::new()));
}

#[test]
fn a_hidden_tile_pauses_its_camera_once_and_a_reconnect_keeps_it_paused() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| !d.tiles.is_empty()));

    let hidden = [(camera_tile(PEER, "PEERDEVICE"), TileSight::Hidden)];
    let paused = vec![(peer(), CameraView::Hidden)];
    call.shared.show_tile_sights(&hidden);
    call.shared.show_tile_sights(&hidden);
    assert!(call.run_until(|_| !camera_views(&harness).is_empty()));
    assert_eq!(camera_views(&harness), std::slice::from_ref(&paused));

    harness.restart_sfu_without(Vec::new());
    assert!(
        call.run_until(|_| camera_views(&harness).len() == 2),
        "the new media session was not told: {:?}",
        camera_views(&harness)
    );
    assert_eq!(camera_views(&harness).last(), Some(&paused));

    call.shared.show_tile_sights(&[(
        camera_tile(PEER, "PEERDEVICE"),
        TileSight::Drawn {
            width: 2560,
            height: 1440,
        },
    )]);
    assert!(call.run_until(|_| camera_views(&harness).len() == 3));
    assert_eq!(
        camera_views(&harness).last(),
        Some(&vec![(peer(), CameraView::Full)])
    );
}
