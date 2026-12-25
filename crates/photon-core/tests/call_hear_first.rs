//! Someone the user hears over the others: while they speak, everyone else plays quieter on
//! this device, and as they were set a moment after.
#![cfg(feature = "fake")]
#![allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::unwrap_used)]

mod support;
#[path = "support/call_harness.rs"]
mod call_harness;

use std::sync::Arc;

use call_harness::{Call, wait_for};
use photon_api::UserId;
use photon_api::calls::CallApi as _;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::ParticipantId;
use photon_platform::fake::PlaybackChange;
use support::{fake_client, fake_core};

const GM: &str = "@gm:example.test";
const BOB: &str = "@bob:example.test";

fn who(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEVICE".to_owned(),
    }
}

/// The last gain `user` was played at.
fn gain(harness: &FakeCallHarness, user: &str) -> Option<f32> {
    harness.playback_changes().into_iter().rev().find_map(|change| match change {
        PlaybackChange::Volume { user_id, gain } if user_id == user => Some(gain),
        _ => None,
    })
}

fn plays_at(harness: &FakeCallHarness, user: &str, at: f32) -> bool {
    wait_for(|| gain(harness, user).is_some_and(|gain| (gain - at).abs() < 0.001))
}

#[test]
fn everyone_else_goes_quiet_while_the_person_speaks_and_comes_back() {
    let core = fake_core(&fake_client());
    core.hear_first(&UserId::new(GM), true);
    assert_eq!(*core.call().snapshot().heard_first, [UserId::new(GM)]);

    let harness = FakeCallHarness::new(vec![who(GM), who(BOB)]);
    let call = Call::of(Arc::clone(core.calls()), Arc::new(harness.clone()));
    assert!(call.run_until(|d| d.members.others.len() == 2));
    call.send(CallControlRequest::SetVolume {
        user_id: BOB.to_owned(),
        percent: 50,
    });
    assert!(plays_at(&harness, BOB, 0.5));

    harness.set_speakers(vec![who(GM)]);
    assert!(plays_at(&harness, BOB, 0.1), "{:?}", harness.playback_changes());
    assert_eq!(gain(&harness, GM), None, "the one heard first plays as before");
    assert_eq!(call.detail().remote.volume(BOB), 50, "his slider stays");

    harness.set_speakers(Vec::new());
    assert!(plays_at(&harness, BOB, 0.5));

    // Everyone alike again, in the middle of a word.
    harness.set_speakers(vec![who(GM)]);
    assert!(plays_at(&harness, BOB, 0.1));
    core.hear_first(&UserId::new(GM), false);
    assert!(plays_at(&harness, BOB, 0.5));
    assert!(core.call().snapshot().heard_first.is_empty());
}
