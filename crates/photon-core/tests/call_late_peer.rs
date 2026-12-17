//! A peer whose Matrix membership arrives before their device joins the SFU still gets a
//! camera tile once they are on the SFU: the refused subscriptions are retried, not dropped.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, run_for, wait_for};

use std::time::{Duration, Instant};

use elementium_platform::call_media::{ParticipantId, TrackKind};
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;

fn late() -> ParticipantId {
    ParticipantId {
        user_id: "@late:example.test".to_owned(),
        device_id: "LATEDEVICE".to_owned(),
    }
}

fn has_camera_of(d: &CallDetail, who: &ParticipantId) -> bool {
    d.tiles
        .iter()
        .any(|t| t.participant.as_ref() == Some(who) && t.kind == TrackKind::Camera)
}

fn camera_attempts(harness: &FakeCallHarness) -> usize {
    harness
        .subscribed()
        .iter()
        .filter(|(who, track)| *who == late() && *track == TrackKind::Camera)
        .count()
}

#[test]
fn a_peer_who_reaches_the_sfu_after_their_membership_gets_a_tile() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);

    harness.set_off_sfu(vec![late()]);
    harness.set_participants(vec![late()]);
    assert!(
        wait_for(|| camera_attempts(&harness) >= 1),
        "the membership never led to a subscribe"
    );
    assert!(
        !has_camera_of(&call.detail(), &late()),
        "subscribed while off the SFU"
    );

    harness.set_off_sfu(Vec::new());
    assert!(
        call.run_until(|d| has_camera_of(d, &late())),
        "no camera tile after the peer reached the SFU; attempts: {:?}",
        harness.subscribed()
    );
    assert_eq!(call.detail().call.participants, 1);
}

#[test]
fn a_peer_who_leaves_before_reaching_the_sfu_is_not_retried() {
    let harness = FakeCallHarness::new(Vec::new());
    let _call = Call::connected(&harness);

    harness.set_off_sfu(vec![late()]);
    harness.set_participants(vec![late()]);
    assert!(wait_for(|| camera_attempts(&harness) >= 1));
    harness.set_participants(Vec::new());
    // Let the membership change land, then outlast two retry ticks.
    run_for(Duration::from_millis(300));
    let after_leave = camera_attempts(&harness);
    run_for(Duration::from_millis(2500));
    assert_eq!(
        camera_attempts(&harness),
        after_leave,
        "a peer who left was retried"
    );
}

#[test]
fn a_peer_who_never_reaches_the_sfu_is_retried_less_and_less() {
    // A device replaced by a new sign-in keeps its call membership for hours; retrying it
    // every tick for all that time costs battery for nothing.
    let harness = FakeCallHarness::new(Vec::new());
    let _call = Call::connected(&harness);
    harness.set_off_sfu(vec![late()]);
    harness.set_participants(vec![late()]);
    assert!(wait_for(|| camera_attempts(&harness) >= 1));
    let first = camera_attempts(&harness);

    run_for(Duration::from_millis(4500));
    let retries = camera_attempts(&harness) - first;
    assert!(
        retries <= 3,
        "{retries} retries in 4.5 s: the retries do not back off"
    );
}

#[test]
fn a_peer_backed_off_for_long_gets_a_tile_as_soon_as_they_reach_the_sfu() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    harness.set_off_sfu(vec![late()]);
    harness.set_participants(vec![late()]);
    assert!(wait_for(|| camera_attempts(&harness) >= 1));
    // Back off to the longest wait: each skip outlasts it, so a retry falls due and fails.
    for _ in 0..7 {
        let before = camera_attempts(&harness);
        harness.advance_clock(Duration::from_secs(31));
        assert!(wait_for(|| camera_attempts(&harness) > before));
    }

    harness.set_off_sfu(Vec::new());
    let reached = Instant::now();
    assert!(
        call.run_until(|d| has_camera_of(d, &late())),
        "no camera tile after the peer reached the SFU"
    );
    assert!(
        reached.elapsed() < Duration::from_secs(3),
        "the tile took {:?}: the backoff held back a peer who is on the SFU",
        reached.elapsed()
    );
}
