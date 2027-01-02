//! A connection that cannot take what is sent gets smaller cameras, then none, and the call
//! says why; the cameras come back with the connection.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;

use std::cell::Cell;

use call_harness::Call;
use photon_api::calls::CamerasHeld;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;
use photon_platform::call_media::CameraView;
use photon_platform::call_media::InboundTrackStats;
use photon_platform::call_media::LinkQuality;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackKind;
use photon_platform::fake::PlaybackChange;

fn person(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: format!("@{user}:example.test"),
        device_id: "DEVICE".to_owned(),
    }
}

fn peer() -> ParticipantId {
    person("peer")
}

/// The peer's voice goes on arriving, and loses `lost` percent, until `done`.
fn loses_until(
    harness: &FakeCallHarness,
    call: &Call,
    lost: f32,
    done: impl Fn(&CallDetail) -> bool,
) -> bool {
    let bytes = Cell::new(harness_bytes());
    call.run_until(|detail| {
        bytes.set(bytes.get().saturating_add(100));
        // No two reports of a loss are quite the same.
        let report = if bytes.get() / 100 % 7 < 3 { 0.5 } else { 0.0 };
        harness.set_inbound(vec![InboundTrackStats {
            participant: peer(),
            kind: Some(TrackKind::Microphone),
            bytes_received: Some(bytes.get()),
            frames_received: 0,
            frames_decrypted: 0,
            frames_decoded: 0,
            decrypt_failures_no_key: 0,
            decrypt_failures_bad_key: 0,
            keyframe_requests_sent: 0,
            fps_shown: None,
            jitter_ms: None,
            packet_loss_pct: Some(lost + report),
            rtt_ms: None,
            playout_underruns: None,
        }]);
        done(detail)
    })
}

/// More than any earlier call of this process counted up to.
fn harness_bytes() -> u64 {
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1 << 40, Ordering::Relaxed)
}

/// What was asked for last, of whom.
fn asked(harness: &FakeCallHarness) -> Option<Vec<(ParticipantId, CameraView)>> {
    harness
        .playback_changes()
        .into_iter()
        .rev()
        .find_map(|change| match change {
            PlaybackChange::CameraViews(views) => Some(views),
            _ => None,
        })
}

#[test]
fn an_overrun_connection_gets_smaller_cameras_then_none_and_says_why() {
    let others = [peer(), person("quiet")];
    let harness = FakeCallHarness::new(others.to_vec());
    let call = Call::connected(&harness);
    assert!(call.run_until(|detail| detail.call.participants == 2));
    let all = |view| Some(others.iter().map(|who| (who.clone(), view)).collect());
    let small = CameraView::Within {
        width: 320,
        height: 180,
    };

    assert!(
        loses_until(&harness, &call, 30.0, |_| {
            asked(&harness) == all(small)
        }),
        "the small camera was never asked for: {:?}",
        asked(&harness)
    );
    assert_eq!(call.detail().cameras_held, CamerasHeld::No);
    assert!(
        loses_until(&harness, &call, 30.0, |detail| {
            detail.cameras_held == CamerasHeld::WeakConnection
        }),
        "the cameras were never turned off"
    );
    assert_eq!(asked(&harness), all(CameraView::Hidden));

    call.shared.video_quality().set_low_bandwidth(true);
    assert!(
        call.run_until(|detail| detail.cameras_held == CamerasHeld::LowBandwidth),
        "the user's own choice was not shown"
    );
    call.shared.video_quality().set_low_bandwidth(false);

    call.shared.video_quality().set_adapts_cameras(false);
    assert!(
        loses_until(&harness, &call, 30.0, |detail| {
            detail.cameras_held == CamerasHeld::No && asked(&harness) == Some(Vec::new())
        }),
        "the cameras stayed away after the user turned this off"
    );
}

#[test]
fn a_single_other_persons_camera_stops_at_once() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|detail| !detail.tiles.is_empty()));
    assert!(
        loses_until(&harness, &call, 30.0, |detail| {
            detail.cameras_held == CamerasHeld::WeakConnection
        }),
        "the camera was never turned off"
    );
    assert_eq!(asked(&harness), Some(vec![(peer(), CameraView::Hidden)]));
}

#[test]
fn a_camera_stays_while_the_loss_is_on_the_other_persons_side() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|detail| !detail.tiles.is_empty()));
    harness.set_weak_links(vec![(peer(), LinkQuality::Poor)]);
    assert!(
        !loses_until(&harness, &call, 30.0, |detail| {
            detail.cameras_held != CamerasHeld::No
        }),
        "the camera was held back for a connection that is fine"
    );
}
