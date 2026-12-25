//! The breakout rooms of the running call (spec 021 B25): this device plays the people of its own
//! room alone, and goes on sending.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;

use std::collections::BTreeSet;

use call_harness::{Call, wait_for};
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::stage::{Speakers, Within};
use photon_platform::call_media::ParticipantId;
use photon_platform::fake::PlaybackChange;

const AMY: &str = "@amy:example.test";
const BOB: &str = "@bob:example.test";

fn who(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEVICE".to_owned(),
    }
}

fn gain(harness: &FakeCallHarness, user: &str) -> Option<f32> {
    let changes = harness.playback_changes();
    changes.into_iter().rev().find_map(|change| match change {
        PlaybackChange::Volume { user_id, gain } if user_id == user => Some(gain),
        _ => None,
    })
}

#[test]
fn only_the_own_room_is_heard_until_everybody_is_back() {
    let harness = FakeCallHarness::new(vec![who(AMY), who(BOB)]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 2 && d.controls.microphone_live));
    let mine = BTreeSet::from([harness.own().user_id, AMY.to_owned()]);
    let room = Speakers::default().of(Within::These(mine));
    call.send(CallControlRequest::SetSpeakers(room));
    assert!(wait_for(|| gain(&harness, BOB) == Some(0.0)));
    assert_eq!(gain(&harness, AMY), None, "she plays as before");
    assert!(call.detail().controls.microphone_live);

    call.send(CallControlRequest::SetSpeakers(Speakers::default()));
    assert!(wait_for(|| gain(&harness, BOB) == Some(1.0)));
}
