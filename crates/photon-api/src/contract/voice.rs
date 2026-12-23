//! The contract of [`VoiceApi`]: the Voice profile by default, a picked profile shown and in
//! effect, refused edits changing nothing, and the mic test starting and stopping.

use super::{Contract, Failures, expect_eq};
use crate::voice::{
    Decibels, InputProfile, Sensitivity, VoiceApi, VoiceEdit, VoiceEditError, VoicePrefs,
    VoiceStages,
};

/// Run the checks every `VoiceApi` must pass, each on its own `make()`. The subject has no
/// processing upstream of its microphone.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn voice_contract<C: VoiceApi>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: VoiceApi>() -> Contract<C> {
    Contract::new("voice")
        .check("a_new_core_uses_the_voice_profile", starts_on_voice)
        .check("a_picked_profile_is_shown_and_in_effect", picked_profile)
        .check(
            "one_changed_stage_makes_the_profile_custom",
            one_stage_custom,
        )
        .check("custom_cannot_be_picked", custom_refused)
        .check("a_refused_edit_changes_nothing", refused_changes_nothing)
        .check("the_mic_test_starts_and_stops", mic_test)
        .check("the_talk_key_counts_only_with_push_to_talk", talk_key)
}

fn starts_on_voice<C: VoiceApi>(core: &C) -> Result<(), String> {
    let vm = core.voice().snapshot();
    expect_eq("prefs", &vm.prefs, &VoicePrefs::default())?;
    expect_eq("in effect", &vm.in_effect, &VoiceStages::default())?;
    expect_eq("upstream", &vm.upstream, &None)?;
    expect_eq("testing", &vm.testing, &false)
}

fn picked_profile<C: VoiceApi>(core: &C) -> Result<(), String> {
    core.edit_voice(VoiceEdit::Profile(InputProfile::MusicAndTeaching))
        .map_err(|error| format!("the edit was refused: {error}"))?;
    let vm = core.voice().snapshot();
    expect_eq(
        "profile",
        &vm.prefs.profile(),
        &InputProfile::MusicAndTeaching,
    )?;
    expect_eq(
        "in effect",
        &Some(vm.in_effect),
        &VoiceStages::of(InputProfile::MusicAndTeaching),
    )
}

fn one_stage_custom<C: VoiceApi>(core: &C) -> Result<(), String> {
    core.edit_voice(VoiceEdit::AutoGain(false))
        .map_err(|error| format!("the edit was refused: {error}"))?;
    let vm = core.voice().snapshot();
    expect_eq("profile", &vm.prefs.profile(), &InputProfile::Custom)?;
    expect_eq("auto gain in effect", &vm.in_effect.auto_gain, &false)
}

fn custom_refused<C: VoiceApi>(core: &C) -> Result<(), String> {
    expect_eq(
        "edit",
        &core.edit_voice(VoiceEdit::Profile(InputProfile::Custom)),
        &Err(VoiceEditError::CustomIsNotPickable),
    )
}

fn refused_changes_nothing<C: VoiceApi>(core: &C) -> Result<(), String> {
    let before = core.voice().snapshot().prefs.clone();
    let given = Decibels(40);
    expect_eq(
        "edit",
        &core.edit_voice(VoiceEdit::Sensitivity(Sensitivity::Threshold(given))),
        &Err(VoiceEditError::ThresholdOutOfRange { given }),
    )?;
    expect_eq("prefs", &core.voice().snapshot().prefs, &before)
}

fn mic_test<C: VoiceApi>(core: &C) -> Result<(), String> {
    core.set_mic_test(true);
    expect_eq(
        "testing after start",
        &core.voice().snapshot().testing,
        &true,
    )?;
    core.set_mic_test(false);
    expect_eq(
        "testing after stop",
        &core.voice().snapshot().testing,
        &false,
    )
}

fn talk_key<C: VoiceApi>(core: &C) -> Result<(), String> {
    core.push_to_talk(true);
    expect_eq(
        "talking with push to talk off",
        &core.voice().snapshot().talking,
        &false,
    )?;
    core.edit_voice(VoiceEdit::PushToTalk(true))
        .map_err(|error| format!("the edit was refused: {error}"))?;
    core.push_to_talk(true);
    expect_eq("talking, held", &core.voice().snapshot().talking, &true)?;
    core.push_to_talk(false);
    expect_eq("talking, let go", &core.voice().snapshot().talking, &false)
}
