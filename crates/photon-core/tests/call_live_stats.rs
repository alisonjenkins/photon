//! The live connection readout over a running call: the media is asked for its numbers only
//! while the readout is open, and the readout does not outlive the call.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;
use call_harness::run_for;
use call_harness::wait_for;

use std::time::Duration;

use photon_api::live_stats::LiveStatsVm;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackId;
use photon_platform::call_media::TrackKind;
use photon_platform::track_reading::TrackReading;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn microphone(loss_pct: f32) -> TrackReading {
    TrackReading {
        participant: peer(),
        kind: TrackKind::Microphone,
        track_id: TrackId("TR_1".to_owned()),
        round_trip_ms: Some(30.0),
        loss_pct: Some(loss_pct),
        jitter_ms: Some(4.0),
        kbps: Some(40),
        frames: 0,
        size: None,
    }
}

fn loss_shown(call: &Call) -> Option<f32> {
    match &*call.shared.live_stats().vm().snapshot() {
        LiveStatsVm::People(people) => people
            .iter()
            .find(|person| person.user.as_str() == PEER)
            .and_then(|person| person.loss_pct),
        LiveStatsVm::Closed | LiveStatsVm::Measuring | LiveStatsVm::NotMeasured => None,
    }
}

#[test]
fn the_media_is_asked_only_while_the_readout_is_open() {
    let harness = FakeCallHarness::new(vec![peer()]);
    harness.set_track_readings(Some(vec![microphone(1.0)]));
    let call = Call::connected(&harness);
    run_for(Duration::from_secs(10));
    assert_eq!(harness.track_readings_asked(), 0, "asked while closed");

    call.shared.live_stats().show(true);
    assert!(wait_for(|| loss_shown(&call) == Some(1.0)));
    harness.set_track_readings(Some(vec![microphone(5.0)]));
    assert!(wait_for(|| loss_shown(&call) == Some(5.0)));

    let before = harness.track_readings_asked();
    run_for(Duration::from_secs(10));
    let asked = harness.track_readings_asked().saturating_sub(before);
    assert!((5..=12).contains(&asked), "asked {asked} times in 10 s");

    call.shared.live_stats().show(false);
    let closed = harness.track_readings_asked();
    run_for(Duration::from_secs(10));
    assert_eq!(
        harness.track_readings_asked(),
        closed,
        "asked after closing"
    );
}

#[test]
fn leaving_the_call_closes_the_readout() {
    let harness = FakeCallHarness::new(vec![peer()]);
    harness.set_track_readings(Some(vec![microphone(1.0)]));
    let call = Call::connected(&harness);
    call.shared.live_stats().show(true);
    assert!(wait_for(|| loss_shown(&call) == Some(1.0)));

    call.send(CallControlRequest::Leave);
    assert!(
        wait_for(|| *call.shared.live_stats().vm().snapshot() == LiveStatsVm::Closed),
        "the readout outlived the call"
    );
}
