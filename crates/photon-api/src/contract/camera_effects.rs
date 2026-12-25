//! The contract of [`CameraEffectsApi`]: no effect by default, a chosen effect shown and in
//! effect, and the per-camera override kept.

use super::{Contract, Failures, expect_eq};
use crate::camera_effects::{
    BlurStrength, CameraEffect, CameraEffectEdit, CameraEffectPrefs, CameraEffectsApi,
    CameraFilter, EffectPath,
};

/// Run the checks every `CameraEffectsApi` must pass, each on its own `make()`. The subject's
/// camera is not a virtual one.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn camera_effects_contract<C: CameraEffectsApi>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: CameraEffectsApi>() -> Contract<C> {
    Contract::new("camera effects")
        .check("a_new_core_applies_no_effect", starts_off)
        .check("a_chosen_effect_is_shown_and_in_effect", chosen_effect)
        .check("the_path_preference_is_kept", path_kept)
        .check("keeping_others_is_kept", others_kept)
        .check("brightening_is_kept_beside_the_background", brighten_kept)
        .check("softening_is_kept_beside_the_brightening", soften_kept)
        .check("a_filter_is_kept_beside_the_background", filter_kept)
        .check("effects_anyway_is_kept_per_camera", anyway_kept)
}

fn edit<C: CameraEffectsApi>(core: &C, edit: CameraEffectEdit) -> Result<(), String> {
    core.edit_camera_effect(edit)
        .map_err(|error| format!("the edit was refused: {error}"))
}

fn starts_off<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    let vm = core.camera_effects().snapshot();
    expect_eq("prefs", &vm.prefs, &CameraEffectPrefs::default())?;
    expect_eq("in effect", &vm.in_effect, &CameraEffect::Off)?;
    expect_eq("running", &vm.running, &None)
}

fn chosen_effect<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    let blur = CameraEffect::Blur(BlurStrength::Light);
    edit(core, CameraEffectEdit::Effect(blur.clone()))?;
    let vm = core.camera_effects().snapshot();
    expect_eq("chosen", &vm.prefs.effect, &blur)?;
    expect_eq("in effect", &vm.in_effect, &blur)
}

fn path_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(core, CameraEffectEdit::Path(EffectPath::Cpu))?;
    expect_eq(
        "path",
        &core.camera_effects().snapshot().prefs.path,
        &EffectPath::Cpu,
    )
}

fn others_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(core, CameraEffectEdit::KeepOthers(true))?;
    let kept = core.camera_effects().snapshot().prefs.keep_others;
    expect_eq("keep others", &kept, &true)
}

fn brighten_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(core, CameraEffectEdit::Brighten(true))?;
    let vm = core.camera_effects().snapshot();
    expect_eq("brighten", &vm.prefs.brighten, &true)?;
    expect_eq("in effect", &vm.in_effect, &CameraEffect::Off)
}

fn soften_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(core, CameraEffectEdit::Soften(true))?;
    let vm = core.camera_effects().snapshot();
    expect_eq("soften", &vm.prefs.soften, &true)?;
    expect_eq("brighten", &vm.prefs.brighten, &false)
}

fn filter_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(core, CameraEffectEdit::Filter(CameraFilter::Sepia))?;
    let vm = core.camera_effects().snapshot();
    expect_eq("filter", &vm.prefs.filter, &CameraFilter::Sepia)?;
    expect_eq("in effect", &vm.in_effect, &CameraEffect::Off)
}

fn anyway_kept<C: CameraEffectsApi>(core: &C) -> Result<(), String> {
    edit(
        core,
        CameraEffectEdit::EffectsAnyway {
            camera: "obs".into(),
            on: true,
        },
    )?;
    expect_eq(
        "cameras",
        &core.camera_effects().snapshot().prefs.effects_anyway_on,
        &vec!["obs".into()],
    )
}
