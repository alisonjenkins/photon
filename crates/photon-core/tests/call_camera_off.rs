//! A device that turns its camera off loses its camera tile, so the stage shows its avatar
//! instead of the last frame it sent; turning the camera back on brings the tile back.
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
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;

/// A second device of this user, as when the same person also joins from another client.
fn other_device(harness: &FakeCallHarness) -> ParticipantId {
    ParticipantId {
        user_id: harness.own().user_id,
        device_id: "OTHERDEVICE".to_owned(),
    }
}

fn has_camera_tile_of(d: &CallDetail, who: &ParticipantId) -> bool {
    d.tiles
        .iter()
        .any(|t| t.kind == TrackKind::Camera && t.participant.as_ref() == Some(who))
}

fn is_member(d: &CallDetail, who: &ParticipantId) -> bool {
    d.members.others.contains(who)
}

#[test]
fn a_camera_turned_off_gives_way_to_the_avatar_and_comes_back_on() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let other = other_device(&harness);

    harness.set_participants(vec![other.clone()]);
    assert!(
        call.run_until(|d| has_camera_tile_of(d, &other)),
        "the second device never got a camera tile"
    );

    harness.set_cameras_off(vec![other.clone()]);
    assert!(
        call.run_until(|d| !has_camera_tile_of(d, &other)),
        "the camera tile stayed after the camera was turned off"
    );
    // Still in the call, so the stage gives them an avatar in place of the tile.
    assert!(is_member(&call.detail(), &other));
    assert_eq!(call.detail().call.participants, 1);

    harness.set_cameras_off(Vec::new());
    assert!(
        call.run_until(|d| has_camera_tile_of(d, &other)),
        "the camera tile did not come back when the camera was turned on"
    );
}
