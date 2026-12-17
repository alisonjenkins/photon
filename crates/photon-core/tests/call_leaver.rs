//! A device that leaves the call loses its tile, its member entry and its place in the count,
//! whether the leave shows in the Matrix membership or on the SFU first.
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
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::status::CallDetail;

/// A second device of this user, as when the same person also joins from another client.
fn other_device(harness: &FakeCallHarness) -> ParticipantId {
    ParticipantId {
        user_id: harness.own().user_id,
        device_id: "OTHERDEVICE".to_owned(),
    }
}

fn has_tile_of(d: &CallDetail, who: &ParticipantId) -> bool {
    d.tiles.iter().any(|t| t.participant.as_ref() == Some(who))
}

fn is_member(d: &CallDetail, who: &ParticipantId) -> bool {
    d.members.others.contains(who)
}

#[test]
fn a_device_that_leaves_the_membership_loses_its_tile() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let other = other_device(&harness);

    harness.set_participants(vec![other.clone()]);
    assert!(
        call.run_until(|d| has_tile_of(d, &other) && is_member(d, &other)),
        "the second device never got a tile"
    );

    harness.set_participants(Vec::new());
    assert!(
        call.run_until(|d| !has_tile_of(d, &other)),
        "the device that left kept its tile"
    );
    assert!(call.run_until(|d| !is_member(d, &other)));
    assert!(call.run_until(|d| d.call.participants == 0));
}

#[test]
fn a_device_that_drops_off_the_sfu_loses_its_tile_and_gets_it_back_on_return() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);
    let other = other_device(&harness);

    harness.set_participants(vec![other.clone()]);
    assert!(call.run_until(|d| has_tile_of(d, &other)));

    // Gone from the SFU while its membership lingers, as after a crash or a closed tab.
    harness.set_off_sfu(vec![other.clone()]);
    assert!(
        call.run_until(|d| !has_tile_of(d, &other)),
        "the device that left the SFU kept its tile"
    );
    assert!(call.run_until(|d| d.call.participants == 0));

    harness.set_off_sfu(Vec::new());
    assert!(
        call.run_until(|d| has_tile_of(d, &other)),
        "the device that came back to the SFU got no tile"
    );
}
