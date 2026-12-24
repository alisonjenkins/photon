//! The connection of the person whose card is open is read from the running call, and only
//! theirs.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use std::time::Duration;

use call_harness::Call;
use call_harness::run_for;
use call_harness::wait_for;

use photon_api::UserId;
use photon_api::connection::Carries;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::InboundTrackStats;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackKind;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn voice(bytes: u64) -> InboundTrackStats {
    InboundTrackStats {
        participant: peer(),
        kind: Some(TrackKind::Microphone),
        bytes_received: Some(bytes),
        frames_received: 0,
        frames_decrypted: 0,
        frames_decoded: 0,
        decrypt_failures_no_key: 0,
        decrypt_failures_bad_key: 0,
        keyframe_requests_sent: 0,
        fps_shown: None,
        jitter_ms: None,
        packet_loss_pct: Some(2.0),
        rtt_ms: Some(30.0),
        playout_underruns: None,
    }
}

#[test]
fn the_watched_persons_connection_is_read_from_the_call_and_ends_with_it() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    let connection = call.shared.connection();
    harness.set_inbound(vec![voice(0)]);
    run_for(Duration::from_secs(3));
    assert!(
        connection.vm().snapshot().is_none(),
        "read with nobody watched"
    );

    connection.watch(Some(&UserId::new(PEER)));
    run_for(Duration::from_millis(1500));
    harness.set_inbound(vec![voice(40_000)]);
    assert!(
        wait_for(|| {
            connection
                .vm()
                .snapshot()
                .as_ref()
                .as_ref()
                .is_some_and(|vm| {
                    vm.user.as_str() == PEER
                        && vm.round_trip_ms == Some(30.0)
                        && vm.tracks.first().is_some_and(|track| {
                            track.carries == Carries::Voice
                                && track.kbps > 0
                                && track.lost_percent == Some(2.0)
                        })
                })
        }),
        "the peer's voice was never measured"
    );

    call.send(CallControlRequest::Leave);
    assert!(
        wait_for(|| connection.vm().snapshot().is_none()),
        "the figures outlived the call"
    );
}
