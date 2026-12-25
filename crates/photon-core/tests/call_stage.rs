//! A stage in the running call (spec 021 B24): whoever is not on it is silent here, and sends
//! nothing when it is this user.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;

use std::collections::BTreeSet;

use call_harness::{Call, wait_for};
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::stage::Speakers;
use photon_platform::call_media::ParticipantId;
use photon_platform::fake::PlaybackChange;

const GM: &str = "@gm:example.test";
const BOB: &str = "@bob:example.test";

fn who(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEVICE".to_owned(),
    }
}

fn on_stage(people: &[&str]) -> CallControlRequest {
    let people: BTreeSet<String> = people.iter().map(|user| (*user).to_owned()).collect();
    CallControlRequest::SetSpeakers(Speakers::only(people))
}

fn plays_at(harness: &FakeCallHarness, user: &str, at: f32) -> bool {
    wait_for(|| {
        let last = harness
            .playback_changes()
            .into_iter()
            .rev()
            .find_map(|change| match change {
                PlaybackChange::Volume { user_id, gain } if user_id == user => Some(gain),
                _ => None,
            });
        last.is_some_and(|gain| (gain - at).abs() < 0.001)
    })
}

#[test]
fn only_the_speakers_are_heard_whatever_their_volume() {
    let harness = FakeCallHarness::new(vec![who(GM), who(BOB)]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    let me = harness.own().user_id;
    call.send(on_stage(&[GM, &me]));
    assert!(
        plays_at(&harness, BOB, 0.0),
        "{:?}",
        harness.playback_changes()
    );
    call.send(CallControlRequest::SetVolume {
        user_id: BOB.to_owned(),
        percent: 150,
    });
    assert!(call.run_until(|d| d.remote.volume(BOB) == 150));
    assert!(
        plays_at(&harness, BOB, 0.0),
        "{:?}",
        harness.playback_changes()
    );
    assert!(
        call.detail().controls.microphone_live,
        "a speaker's own stays on"
    );

    call.send(CallControlRequest::SetSpeakers(Speakers::default()));
    assert!(plays_at(&harness, BOB, 1.5));
}

#[test]
fn a_listener_sends_nothing_even_after_hearing_the_others_again() {
    let harness = FakeCallHarness::new(vec![who(GM)]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.controls.microphone_live));
    call.send(CallControlRequest::SetDeafened(true));
    assert!(call.run_until(|d| d.controls.deafened));
    call.send(on_stage(&[GM]));
    call.send(CallControlRequest::SetDeafened(false));
    assert!(call.run_until(|d| !d.controls.deafened));
    assert!(call.run_until(|d| !d.controls.microphone_live));

    call.send(CallControlRequest::SetSpeakers(Speakers::default()));
    call.send(CallControlRequest::SetMuted(false));
    assert!(call.run_until(|d| d.controls.microphone_live));
}
