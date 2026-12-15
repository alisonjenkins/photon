//! The call's join and leave sounds, pushed as `Event::PlaySound` when the running call
//! reports a change of members, with no Bevy: the core decides, a frontend only plays.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use elementium_platform::call_media::ParticipantId;
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::sounds::SoundId;
use photon_core::FakeCore;
use photon_core::call::members::CallMembers;
use photon_core::call::status::CallDetail;
use support::{fake_client, fake_core};

fn id(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
    }
}

/// This device in a call with `others`.
fn held(others: &[ParticipantId]) -> CallDetail {
    CallDetail {
        members: CallMembers {
            own: Some(id("@me:example.org", "PHONE")),
            others: others.to_vec(),
        },
        ..CallDetail::default()
    }
}

fn core_with_recorder() -> (FakeCore, Arc<Recorder>) {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    (core, recorder)
}

fn sounds(recorder: &Recorder) -> Vec<SoundId> {
    recorder
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::PlaySound(sound) => Some(sound),
            _ => None,
        })
        .collect()
}

#[test]
fn joining_and_leaving_a_call_push_their_sounds() {
    let (core, recorder) = core_with_recorder();
    core.calls()
        .publish_detail(held(&[id("@amy:example.org", "LAPTOP")]));
    core.calls().publish_detail(CallDetail::default());
    assert_eq!(
        sounds(&recorder),
        [SoundId::CallJoin, SoundId::CallLeave],
        "joining is one sound, however many are already there"
    );
}

#[test]
fn people_arriving_and_going_push_their_sounds() {
    let (core, recorder) = core_with_recorder();
    core.calls().publish_detail(held(&[]));
    core.calls()
        .publish_detail(held(&[id("@amy:example.org", "LAPTOP")]));
    core.calls().publish_detail(held(&[]));
    assert_eq!(
        sounds(&recorder),
        [SoundId::CallJoin, SoundId::CallJoin, SoundId::CallLeave]
    );
}

#[test]
fn a_change_that_moves_no_one_pushes_nothing() {
    let (core, recorder) = core_with_recorder();
    core.calls().publish_detail(held(&[]));
    let mut muted = held(&[]);
    muted.controls.microphone_live = false;
    core.calls().publish_detail(muted);
    core.calls()
        .publish_detail(held(&[id("@me:example.org", "LAPTOP")]));
    assert_eq!(
        sounds(&recorder),
        [SoundId::CallJoin],
        "a control change or this user's own other device is not a sound"
    );
}
