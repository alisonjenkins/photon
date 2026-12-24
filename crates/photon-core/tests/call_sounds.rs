//! The call's join and leave sounds, pushed as `Event::PlaySound` when the running call
//! reports a change of members, with no Bevy: the core decides, a frontend only plays.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_platform::call_media::ParticipantId;
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::settings::{Edit, SettingsApi};
use photon_api::sounds::BoardSound;
use photon_api::sounds::SoundId;
use photon_core::FakeCore;
use photon_core::call::members::CallMembers;
use photon_core::call::state::{CallError, CallState, JoiningProgress, ReconnectPhase};
use photon_core::call::status::CallDetail;
use photon_core::settings::sections::sounds::{PAGE, TEST_ACTION, TEST_ROW, TEST_SOUND};
use support::{StillClock, fake_client, unthrottled_core};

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
    attached(unthrottled_core(&fake_client()))
}

fn attached(core: FakeCore) -> (FakeCore, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    (core, recorder)
}

fn sounds(recorder: &Recorder) -> Vec<SoundId> {
    played(recorder)
        .into_iter()
        .map(|(sound, _)| sound)
        .collect()
}

/// Each pushed sound with the volume it is to be played at.
fn played(recorder: &Recorder) -> Vec<(SoundId, u8)> {
    recorder
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::PlaySound { sound, volume } => Some((sound, volume)),
            _ => None,
        })
        .collect()
}

fn edit(core: &FakeCore, row: &str, edit: Edit) {
    core.edit_setting(PAGE.id, row, edit)
        .expect("the sounds page takes the edit");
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

#[test]
fn a_sound_switched_off_is_not_pushed_and_the_rest_still_are() {
    let (core, recorder) = core_with_recorder();
    edit(&core, "calls", Edit::Toggle(false));
    core.calls()
        .publish_detail(held(&[id("@amy:example.org", "LAPTOP")]));
    assert_eq!(sounds(&recorder), [], "call sounds are switched off");
    edit(&core, "calls", Edit::Toggle(true));
    edit(&core, "enabled", Edit::Toggle(false));
    core.calls().publish_detail(CallDetail::default());
    assert_eq!(sounds(&recorder), [], "every sound is switched off");
}

#[test]
fn a_sound_repeated_within_the_gap_is_pushed_once() {
    let (core, recorder) = attached(fake_core_at_one_instant());
    core.calls().publish_detail(held(&[]));
    core.calls()
        .publish_detail(held(&[id("@amy:example.org", "LAPTOP")]));
    core.calls().publish_detail(CallDetail::default());
    assert_eq!(
        sounds(&recorder),
        [SoundId::CallJoin, SoundId::CallLeave],
        "the second join came too soon after the first; the leave is a sound of its own"
    );
}

#[test]
fn a_pushed_sound_carries_the_volume_set() {
    let (core, recorder) = core_with_recorder();
    edit(&core, "volume", Edit::Number(35));
    core.calls().publish_detail(held(&[]));
    assert_eq!(played(&recorder), [(SoundId::CallJoin, 35)]);
}

#[test]
fn the_play_button_pushes_the_sample_sound_through_the_same_switches() {
    let (core, recorder) = core_with_recorder();
    edit(&core, TEST_ROW, Edit::Action(TEST_ACTION));
    assert_eq!(sounds(&recorder), [TEST_SOUND]);
    edit(&core, "enabled", Edit::Toggle(false));
    edit(&core, TEST_ROW, Edit::Action(TEST_ACTION));
    assert_eq!(sounds(&recorder), [TEST_SOUND], "sounds are switched off");
}

fn fake_core_at_one_instant() -> FakeCore {
    support::fake_core(&fake_client()).with_clock(Arc::new(StillClock))
}

#[test]
fn the_play_button_only_answers_its_own_page_row_and_action() {
    let (core, recorder) = core_with_recorder();
    let _ = core.edit_setting("some-other-page", TEST_ROW, Edit::Action(TEST_ACTION));
    assert!(
        sounds(&recorder).is_empty(),
        "another page's button plays nothing"
    );

    let _ = core.edit_setting(PAGE.id, "some-other-row", Edit::Action(TEST_ACTION));
    assert!(
        sounds(&recorder).is_empty(),
        "another row's action plays nothing"
    );
}

/// [`held`] with nobody else, with the call in `state`.
fn alone(state: CallState) -> CallDetail {
    let mut detail = held(&[]);
    detail.call.state = state;
    detail.controls.microphone_live = true;
    detail
}

const RECONNECTING: CallState = CallState::Reconnecting {
    attempt: 1,
    phase: ReconnectPhase::InFlight,
};

/// The sounds of the call going through `details`, after the one of joining.
fn sounds_through(details: Vec<CallDetail>) -> Vec<SoundId> {
    let (core, recorder) = core_with_recorder();
    for detail in details {
        core.calls().publish_detail(detail);
    }
    let sounds = sounds(&recorder);
    assert_eq!(sounds.first(), Some(&SoundId::CallJoin));
    sounds.into_iter().skip(1).collect()
}

#[test]
fn muting_and_unmuting_in_a_call_each_push_their_sound() {
    let mut muted = alone(CallState::Connected);
    muted.controls.microphone_live = false;
    let live = alone(CallState::Connected);
    assert_eq!(
        sounds_through(vec![live.clone(), muted.clone(), muted, live]),
        [SoundId::Mute, SoundId::Unmute]
    );
}

#[test]
fn muting_twice_at_once_pushes_both_so_the_last_sound_is_the_true_one() {
    let (core, recorder) = attached(fake_core_at_one_instant());
    for live in [true, false, true, false] {
        let mut detail = alone(CallState::Connected);
        detail.controls.microphone_live = live;
        core.calls().publish_detail(detail);
    }
    assert_eq!(sounds(&recorder).last(), Some(&SoundId::Mute));
    assert_eq!(sounds(&recorder).len(), 4);
}

#[test]
fn the_microphone_starting_with_the_call_or_going_with_it_is_no_sound() {
    let mut joining = alone(CallState::Joining(JoiningProgress::default()));
    joining.controls.microphone_live = false;
    let sounds = sounds_through(vec![
        joining,
        alone(CallState::Connected),
        CallDetail::default(),
    ]);
    assert_eq!(sounds, [SoundId::CallLeave]);
}

#[test]
fn a_lost_connection_pushes_its_sound_once_and_again_when_it_is_given_up() {
    let up = alone(CallState::Connected);
    let again = alone(RECONNECTING);
    assert_eq!(
        sounds_through(vec![up.clone(), again.clone(), again.clone(), up.clone()]),
        [SoundId::CallDropped]
    );
    let failed = alone(CallState::Failed(CallError::ReconnectGaveUp { attempts: 5 }));
    assert_eq!(
        sounds_through(vec![up, again, failed]),
        [SoundId::CallDropped, SoundId::CallDropped]
    );
}

#[test]
fn a_share_that_ends_pushes_its_sound_and_one_that_starts_does_not() {
    let up = alone(CallState::Connected);
    let mut own = up.clone();
    own.controls.screen_live = true;
    let mut theirs = up.clone();
    theirs.remote.sharing = vec!["@amy:example.org".to_owned()];
    assert_eq!(
        sounds_through(vec![up.clone(), own, up.clone()]),
        [SoundId::ShareEnded]
    );
    assert_eq!(sounds_through(vec![up.clone(), theirs, up]), [SoundId::ShareEnded]);
}

/// This device in a call with its microphone on, or muted.
fn in_call(microphone_live: bool) -> CallDetail {
    let mut detail = held(&[]);
    detail.call.state = CallState::Connected;
    detail.controls.microphone_live = microphone_live;
    detail
}

#[test]
fn a_sound_played_into_the_call_goes_out_and_is_heard_here_each_time() {
    let (core, recorder) = core_with_recorder();
    // What you play is heard here even with Photon's own sounds off.
    edit(&core, TEST_ROW, Edit::Toggle(false));
    core.calls().publish_detail(in_call(true));
    core.calls().play_to_call(BoardSound::TaDa);
    core.calls().play_to_call(BoardSound::TaDa);
    assert!(core.calls().voice().sounds().is_playing());
    let ta_da = SoundId::Board(BoardSound::TaDa);
    assert_eq!(sounds(&recorder), [ta_da, ta_da]);
}

#[test]
fn a_muted_microphone_plays_nothing_into_the_call() {
    let (core, recorder) = core_with_recorder();
    core.calls().play_to_call(BoardSound::Buzzer);
    core.calls().publish_detail(in_call(false));
    core.calls().play_to_call(BoardSound::Buzzer);
    assert!(!core.calls().voice().sounds().is_playing());
    assert!(!sounds(&recorder).contains(&SoundId::Board(BoardSound::Buzzer)));
}

#[test]
fn muting_and_leaving_cut_a_sound_off() {
    let (core, _recorder) = core_with_recorder();
    for after in [in_call(false), CallDetail::default()] {
        core.calls().publish_detail(in_call(true));
        core.calls().play_to_call(BoardSound::Suspense);
        assert!(core.calls().voice().sounds().is_playing());
        core.calls().publish_detail(after);
        assert!(!core.calls().voice().sounds().is_playing());
    }
}
