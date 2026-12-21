//! Spec 020 through the core: the voice and camera-effect contracts, the choices kept for the
//! next start, and both pages on the settings screen editing the same state as the API.
#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "a test that panics is a failing test"
)]

use std::path::Path;
use std::sync::Arc;

use photon_api::camera_effects::{BlurStrength, CameraEffect, CameraEffectEdit, CameraEffectsApi};
use photon_api::contract::camera_effects::camera_effects_contract;
use photon_api::contract::voice::voice_contract;
use photon_api::settings::{Edit, SettingsApi};
use photon_api::voice::{InputProfile, VoiceApi, VoiceEdit};
use photon_core::Core;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};

fn core_over(storage: Arc<dyn SettingsStorage>) -> Core<()> {
    let service = SettingsService::new(storage, Some(Path::new("/data").to_path_buf()), || {});
    Core::new(()).0.with_settings(service)
}

fn fresh() -> Core<()> {
    core_over(Arc::new(MemoryStorage::default()))
}

#[test]
fn the_core_passes_the_voice_contract() {
    if let Err(failures) = voice_contract(fresh) {
        panic!("{failures}");
    }
}

#[test]
fn the_core_passes_the_camera_effects_contract() {
    if let Err(failures) = camera_effects_contract(fresh) {
        panic!("{failures}");
    }
}

#[test]
fn voice_and_camera_choices_are_there_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let first = core_over(Arc::clone(&storage));
    first
        .edit_voice(VoiceEdit::Profile(InputProfile::MusicAndTeaching))
        .expect("the profile was refused");
    first
        .edit_camera_effect(CameraEffectEdit::Effect(CameraEffect::Blur(
            BlurStrength::Strong,
        )))
        .expect("the effect was refused");
    drop(first);
    let next = core_over(storage);
    assert_eq!(
        next.voice().snapshot().prefs.profile(),
        InputProfile::MusicAndTeaching
    );
    assert_eq!(
        next.camera_effects().snapshot().prefs.effect,
        CameraEffect::Blur(BlurStrength::Strong)
    );
}

#[test]
fn the_settings_screen_edits_what_the_api_shows() {
    let core = fresh();
    let pages = core.settings().snapshot();
    let ids: Vec<&str> = pages.pages.iter().map(|page| page.info.id).collect();
    assert!(ids.contains(&"voice") && ids.contains(&"camera"), "{ids:?}");
    core.edit_setting("voice", "profile", Edit::Choose(1))
        .expect("the voice page refused the profile");
    assert_eq!(
        core.voice().snapshot().prefs.profile(),
        InputProfile::VoiceIsolation
    );
    core.edit_setting("camera", "effect", Edit::Choose(1))
        .expect("the camera page refused the effect");
    assert_eq!(
        core.camera_effects().snapshot().in_effect,
        CameraEffect::Blur(BlurStrength::Light)
    );
}

#[test]
fn an_api_edit_redraws_its_settings_page() {
    let core = fresh();
    core.edit_voice(VoiceEdit::AutoGain(false))
        .expect("the edit was refused");
    let pages = core.settings().snapshot();
    let voice = pages
        .pages
        .iter()
        .find(|page| page.info.id == "voice")
        .expect("no voice page");
    let profile = voice
        .rows
        .iter()
        .find(|row| row.id == "profile")
        .expect("no profile row");
    assert!(
        matches!(&profile.control, photon_api::settings::Control::Choice { options, selected } if options.get(*selected).map(String::as_str) == Some("Custom")),
        "{profile:?}"
    );
}
