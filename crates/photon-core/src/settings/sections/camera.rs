//! The Camera page and [`CameraEffectsApi`](photon_api::camera_effects::CameraEffectsApi)'s
//! state (spec 020): the background effect and the preferences around it.
//!
//! This page owns the camera-effect choices: the settings screen and the call's camera menu
//! both edit them here, and both read the one [`CameraEffectVm`] it publishes.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::camera_effects::{
    BackgroundChoice, BackgroundId, BlurStrength, CameraEffect, CameraEffectEdit,
    CameraEffectPrefs, CameraEffectVm, CameraEffectsEditError, EffectPath, Rgb,
};
use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError};
use serde::{Deserialize, Serialize};

use crate::camera_effect::{CameraEffectControl, backdrop_for};
use crate::request_ui_wake;
use crate::settings::{Setting, SettingsService};

/// The page's place in the list: after Voice.
pub const PAGE: PageInfo = PageInfo {
    id: "camera",
    title: "Camera",
    order: 34,
};

const EFFECT: &str = "effect";
const BACKGROUND: &str = "background";
const PATH: &str = "path";
const SKIP_VIRTUAL: &str = "skip_virtual";

/// The colour a removed background becomes unless the person picks another: a dark neutral
/// close to the app's surfaces.
pub const DEFAULT_REMOVE_COLOUR: Rgb = Rgb {
    red: 0x1e,
    green: 0x20,
    blue: 0x24,
};

/// The effect as the file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedEffect {
    #[default]
    Off,
    BlurLight,
    BlurStrong,
    Remove,
    Replace,
}

/// The camera-effect choices in their file. Flat, so a field added later reads as its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct SavedCamera {
    effect: SavedEffect,
    /// The removed background's colour, `[red, green, blue]`.
    colour: [u8; 3],
    /// A built-in background's name, kept while another effect is chosen.
    built_in: Option<String>,
    /// A picked picture's path, kept while another effect is chosen.
    picked: Option<String>,
    cpu_only: bool,
    skip_virtual_cameras: bool,
    effects_anyway_on: Vec<String>,
}

impl Default for SavedCamera {
    fn default() -> Self {
        Self::from(&CameraEffectPrefs::default())
    }
}

impl Setting for SavedCamera {
    const KEY: &'static str = "camera_effects";
}

impl From<&CameraEffectPrefs> for SavedCamera {
    fn from(prefs: &CameraEffectPrefs) -> Self {
        let mut saved = Self {
            effect: SavedEffect::Off,
            colour: [
                DEFAULT_REMOVE_COLOUR.red,
                DEFAULT_REMOVE_COLOUR.green,
                DEFAULT_REMOVE_COLOUR.blue,
            ],
            built_in: None,
            picked: None,
            cpu_only: prefs.path == EffectPath::Cpu,
            skip_virtual_cameras: prefs.skip_virtual_cameras,
            effects_anyway_on: prefs
                .effects_anyway_on
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        match &prefs.effect {
            CameraEffect::Off => {}
            CameraEffect::Blur(BlurStrength::Light) => saved.effect = SavedEffect::BlurLight,
            CameraEffect::Blur(BlurStrength::Strong) => saved.effect = SavedEffect::BlurStrong,
            CameraEffect::Remove(colour) => {
                saved.effect = SavedEffect::Remove;
                saved.colour = [colour.red, colour.green, colour.blue];
            }
            CameraEffect::Replace(BackgroundId::BuiltIn(name)) => {
                saved.effect = SavedEffect::Replace;
                saved.built_in = Some(name.to_string());
            }
            CameraEffect::Replace(BackgroundId::Picked(path)) => {
                saved.effect = SavedEffect::Replace;
                saved.picked = Some(path.to_string());
            }
        }
        saved
    }
}

impl SavedCamera {
    /// The preferences this file holds. A replace with no picture to show is no effect.
    fn prefs(&self) -> CameraEffectPrefs {
        let [red, green, blue] = self.colour;
        let effect = match self.effect {
            SavedEffect::Off => CameraEffect::Off,
            SavedEffect::BlurLight => CameraEffect::Blur(BlurStrength::Light),
            SavedEffect::BlurStrong => CameraEffect::Blur(BlurStrength::Strong),
            SavedEffect::Remove => CameraEffect::Remove(Rgb { red, green, blue }),
            SavedEffect::Replace => match (&self.picked, &self.built_in) {
                (Some(path), _) => {
                    CameraEffect::Replace(BackgroundId::Picked(path.as_str().into()))
                }
                (None, Some(name)) => {
                    CameraEffect::Replace(BackgroundId::BuiltIn(name.as_str().into()))
                }
                (None, None) => CameraEffect::Off,
            },
        };
        let mut effects_anyway_on: Vec<Arc<str>> = self
            .effects_anyway_on
            .iter()
            .map(|camera| Arc::from(camera.as_str()))
            .collect();
        effects_anyway_on.sort();
        effects_anyway_on.dedup();
        CameraEffectPrefs {
            effect,
            path: if self.cpu_only {
                EffectPath::Cpu
            } else {
                EffectPath::Automatic
            },
            skip_virtual_cameras: self.skip_virtual_cameras,
            effects_anyway_on,
        }
    }
}

/// The effects the page offers, in order, given the backgrounds there are.
fn effects(
    prefs: &CameraEffectPrefs,
    backgrounds: &[BackgroundChoice],
) -> Vec<(CameraEffect, &'static str)> {
    let colour = match prefs.effect {
        CameraEffect::Remove(colour) => colour,
        CameraEffect::Off | CameraEffect::Blur(_) | CameraEffect::Replace(_) => {
            DEFAULT_REMOVE_COLOUR
        }
    };
    let mut offered = vec![
        (CameraEffect::Off, "Off"),
        (CameraEffect::Blur(BlurStrength::Light), "Blur"),
        (CameraEffect::Blur(BlurStrength::Strong), "Strong blur"),
        (CameraEffect::Remove(colour), "Remove"),
    ];
    let replace = match &prefs.effect {
        CameraEffect::Replace(id) => Some(id.clone()),
        CameraEffect::Off | CameraEffect::Blur(_) | CameraEffect::Remove(_) => {
            backgrounds.first().map(|choice| choice.id.clone())
        }
    };
    if let Some(id) = replace {
        offered.push((CameraEffect::Replace(id), "Replace"));
    }
    offered
}

/// What the page publishes for `prefs`, with no camera running yet (lane C1 adds it).
fn vm_for(prefs: CameraEffectPrefs, backgrounds: Arc<[BackgroundChoice]>) -> CameraEffectVm {
    CameraEffectVm {
        in_effect: prefs.effect.clone(),
        prefs,
        upstream: None,
        running: None,
        backgrounds,
    }
}

/// The rows for `vm`.
#[must_use]
pub fn rows(vm: &CameraEffectVm) -> Vec<Row> {
    let prefs = &vm.prefs;
    let offered = effects(prefs, &vm.backgrounds);
    let mut rows = vec![
        Row::choice(
            EFFECT,
            "Background",
            offered.iter().map(|(_, label)| *label),
            offered
                .iter()
                .position(|(effect, _)| *effect == prefs.effect)
                .unwrap_or_default(),
        )
        .hint("Blur, remove or replace what is behind you. Your self-view shows what others see."),
    ];
    if let CameraEffect::Replace(chosen) = &prefs.effect
        && vm.backgrounds.len() > 1
    {
        rows.push(Row::choice(
            BACKGROUND,
            "Picture",
            vm.backgrounds.iter().map(|choice| choice.label.to_string()),
            vm.backgrounds
                .iter()
                .position(|choice| choice.id == *chosen)
                .unwrap_or_default(),
        ));
    }
    rows.push(
        Row::choice(
            PATH,
            "Run effects on",
            ["Graphics card when it can", "Processor only"],
            match prefs.path {
                EffectPath::Automatic => 0,
                EffectPath::Cpu => 1,
            },
        )
        .hint("The graphics card uses less battery. Pick the processor if your driver misbehaves."),
    );
    rows.push(
        Row::toggle(
            SKIP_VIRTUAL,
            "Leave virtual cameras alone",
            prefs.skip_virtual_cameras,
        )
        .hint("Cameras from OBS and similar apps usually have their own effects."),
    );
    rows
}

/// The edit a page row means, given the view model it was drawn from.
fn camera_edit(vm: &CameraEffectVm, row: &str, edit: &Edit) -> Option<CameraEffectEdit> {
    match (row, edit) {
        (EFFECT, Edit::Choose(index)) => effects(&vm.prefs, &vm.backgrounds)
            .into_iter()
            .nth(*index)
            .map(|(effect, _)| CameraEffectEdit::Effect(effect)),
        (BACKGROUND, Edit::Choose(index)) => vm
            .backgrounds
            .get(*index)
            .map(|choice| CameraEffectEdit::Effect(CameraEffect::Replace(choice.id.clone()))),
        (PATH, Edit::Choose(0)) => Some(CameraEffectEdit::Path(EffectPath::Automatic)),
        (PATH, Edit::Choose(1)) => Some(CameraEffectEdit::Path(EffectPath::Cpu)),
        (SKIP_VIRTUAL, Edit::Toggle(on)) => Some(CameraEffectEdit::SkipVirtualCameras(*on)),
        _ => None,
    }
}

/// Keeps the camera-effect choices, publishes [`CameraEffectVm`] and shows the Camera page.
#[derive(Debug)]
pub struct CameraPage {
    settings: Mutex<Arc<SettingsService>>,
    vm: Observable<CameraEffectVm>,
    /// Held across read, apply, save and publish, so two edits cannot interleave.
    edit_lock: Mutex<()>,
    /// What every call's camera follows: set from each published view model.
    control: Arc<CameraEffectControl>,
}

impl CameraPage {
    /// The page, shown at once in `settings` with the choices kept there.
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<SavedCamera>();
        let prefs = settings.value::<SavedCamera>().unwrap_or_default().prefs();
        let vm = vm_for(prefs, Arc::from([]));
        let control = Arc::new(CameraEffectControl::default());
        control.set(backdrop_for(&vm.in_effect));
        let page = Self {
            vm: Observable::new(vm, request_ui_wake),
            settings: Mutex::new(settings),
            edit_lock: Mutex::new(()),
            control,
        };
        page.show();
        page
    }

    /// Keep the choices in `settings`, and show the page there, from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        settings.keep::<SavedCamera>();
        let prefs = settings.value::<SavedCamera>().unwrap_or_default().prefs();
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        let backgrounds = Arc::clone(&self.vm.snapshot().backgrounds);
        self.publish(vm_for(prefs, backgrounds));
        self.show();
    }

    /// What every call's camera follows; the core gives it to [`crate::CallShared`].
    #[must_use]
    pub const fn control(&self) -> &Arc<CameraEffectControl> {
        &self.control
    }

    /// Publish `vm`, and have the camera follow the effect in it.
    fn publish(&self, vm: CameraEffectVm) {
        self.control.set(backdrop_for(&vm.in_effect));
        self.vm.publish(vm);
    }

    /// See [`photon_api::camera_effects::CameraEffectsApi::camera_effects`].
    #[must_use]
    pub const fn vm(&self) -> &Observable<CameraEffectVm> {
        &self.vm
    }

    /// See [`photon_api::camera_effects::CameraEffectsApi::edit_camera_effect`].
    ///
    /// # Errors
    /// [`CameraEffectsEditError::Save`] when the choice could not be kept; it still applies
    /// until the next start.
    pub fn edit_camera_effect(&self, edit: CameraEffectEdit) -> Result<(), CameraEffectsEditError> {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = self.vm.snapshot();
        let prefs = before.prefs.clone().apply(edit);
        if prefs == before.prefs {
            return Ok(());
        }
        let backgrounds = Arc::clone(&before.backgrounds);
        drop(before);
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let saved = settings.set(&SavedCamera::from(&prefs));
        self.publish(vm_for(prefs, backgrounds));
        self.show();
        saved
            .map(|_| ())
            .map_err(|error| CameraEffectsEditError::Save {
                reason: error.to_string(),
            })
    }

    /// Applies a settings-screen `edit` to `row`.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] for a row or edit the page does not take, and
    /// [`SettingsEditError::Save`] when the choice could not be kept.
    pub fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let wanted = camera_edit(&self.vm.snapshot(), row, edit).ok_or_else(|| {
            SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            }
        })?;
        self.edit_camera_effect(wanted)
            .map_err(|error| SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: error.to_string(),
            })
    }

    fn show(&self) {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        settings.show(Page {
            info: PAGE,
            rows: rows(&self.vm.snapshot()),
        });
    }
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;
    use crate::settings::parse;

    fn page() -> CameraPage {
        CameraPage::new(Arc::new(SettingsService::in_memory(|| {})))
    }

    #[test]
    fn every_effect_and_preference_round_trips_through_the_file() {
        let effects = [
            CameraEffect::Off,
            CameraEffect::Blur(BlurStrength::Light),
            CameraEffect::Blur(BlurStrength::Strong),
            CameraEffect::Remove(Rgb {
                red: 1,
                green: 2,
                blue: 3,
            }),
            CameraEffect::Replace(BackgroundId::BuiltIn("beach".into())),
            CameraEffect::Replace(BackgroundId::Picked("/home/me/p.png".into())),
        ];
        for effect in effects {
            let prefs = CameraEffectPrefs::default()
                .apply(CameraEffectEdit::Effect(effect.clone()))
                .apply(CameraEffectEdit::Path(EffectPath::Cpu))
                .apply(CameraEffectEdit::SkipVirtualCameras(false))
                .apply(CameraEffectEdit::EffectsAnyway {
                    camera: "obs".into(),
                    on: true,
                });
            assert_eq!(SavedCamera::from(&prefs).prefs(), prefs, "{effect:?}");
        }
    }

    #[test]
    fn every_calls_camera_follows_the_effect_the_page_publishes() {
        use elementium_platform::camera_effect::Backdrop;

        let page = page();
        assert_eq!(page.control().backdrop(), None, "off by default");
        assert_eq!(
            page.edit_camera_effect(CameraEffectEdit::Effect(CameraEffect::Blur(
                BlurStrength::Strong
            ))),
            Ok(())
        );
        assert_eq!(
            page.control().backdrop(),
            Some(Backdrop::Blur { strong: true })
        );
        assert_eq!(
            page.edit_camera_effect(CameraEffectEdit::Effect(CameraEffect::Off)),
            Ok(())
        );
        assert_eq!(page.control().backdrop(), None);
    }

    #[test]
    fn a_replace_with_no_picture_reads_as_no_effect() {
        let saved = parse::<SavedCamera>(br#"{"effect":"replace"}"#);
        assert_eq!(
            saved.ok().map(|saved| saved.prefs().effect),
            Some(CameraEffect::Off)
        );
        assert_eq!(SavedCamera::KEY, "camera_effects");
    }

    #[test]
    fn the_page_offers_blur_and_remove_and_replace_only_with_a_picture() {
        let page = page();
        let labels = |page: &CameraPage| match &rows(&page.vm().snapshot())[0].control {
            photon_api::settings::Control::Choice { options, .. } => options.clone(),
            other => panic!("the effect row is {other:?}"),
        };
        assert_eq!(labels(&page), ["Off", "Blur", "Strong blur", "Remove"]);
        assert_eq!(page.edit(EFFECT, &Edit::Choose(2)), Ok(()));
        assert_eq!(
            page.vm().snapshot().in_effect,
            CameraEffect::Blur(BlurStrength::Strong)
        );
        assert_eq!(page.edit(EFFECT, &Edit::Choose(3)), Ok(()));
        assert_eq!(
            page.vm().snapshot().in_effect,
            CameraEffect::Remove(DEFAULT_REMOVE_COLOUR)
        );
        assert!(matches!(
            page.edit(EFFECT, &Edit::Choose(4)),
            Err(SettingsEditError::UnknownRow { .. })
        ));
    }

    fn pictures(names: &[&str]) -> Arc<[BackgroundChoice]> {
        names
            .iter()
            .map(|name| BackgroundChoice {
                id: BackgroundId::BuiltIn((*name).into()),
                label: (*name).into(),
            })
            .collect()
    }

    fn replacing(name: &str, backgrounds: Arc<[BackgroundChoice]>) -> CameraEffectVm {
        let prefs = CameraEffectPrefs::default().apply(CameraEffectEdit::Effect(
            CameraEffect::Replace(BackgroundId::BuiltIn(name.into())),
        ));
        vm_for(prefs, backgrounds)
    }

    fn picture_row(vm: &CameraEffectVm) -> Option<(usize, usize)> {
        rows(vm)
            .iter()
            .find(|row| row.id == BACKGROUND)
            .map(|row| match &row.control {
                photon_api::settings::Control::Choice { options, selected } => {
                    (options.len(), *selected)
                }
                other => panic!("the picture row is {other:?}"),
            })
    }

    #[test]
    fn the_picture_row_shows_only_when_there_is_a_choice_and_marks_the_chosen_one() {
        assert_eq!(picture_row(&replacing("beach", pictures(&["beach"]))), None);
        let two = replacing("forest", pictures(&["beach", "forest"]));
        assert_eq!(picture_row(&two), Some((2, 1)));
        assert_eq!(
            picture_row(&replacing("beach", pictures(&["beach", "forest"]))),
            Some((2, 0))
        );
        assert_eq!(
            camera_edit(&two, BACKGROUND, &Edit::Choose(0)),
            Some(CameraEffectEdit::Effect(CameraEffect::Replace(
                BackgroundId::BuiltIn("beach".into())
            )))
        );
        assert_eq!(camera_edit(&two, BACKGROUND, &Edit::Choose(2)), None);
    }

    #[test]
    fn the_path_and_virtual_camera_rows_change_their_preferences() {
        let page = page();
        assert_eq!(page.edit(PATH, &Edit::Choose(1)), Ok(()));
        assert_eq!(page.edit(SKIP_VIRTUAL, &Edit::Toggle(false)), Ok(()));
        let prefs = page.vm().snapshot().prefs.clone();
        assert_eq!(prefs.path, EffectPath::Cpu);
        assert!(!prefs.skip_virtual_cameras);
        assert_eq!(page.edit(PATH, &Edit::Choose(0)), Ok(()));
        assert_eq!(page.vm().snapshot().prefs.path, EffectPath::Automatic);
    }
}
