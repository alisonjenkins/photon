//! The microphone's processing and the camera's background effect (spec 020).
//!
//! They are kept as the core last showed them, for the call's microphone and camera menus.
//! The Voice and Camera pages themselves come through the settings screen.

use photon_api::camera_effects::CameraEffectVm;
use photon_api::frontend::{CameraEffectsView, VoiceView};
use photon_api::voice::VoiceVm;

/// The voice choices as the core last showed them.
#[derive(Debug, Default)]
pub struct VoicePanel {
    shown: Option<VoiceVm>,
    /// Bumped on every show, so a view redraws only when something changed.
    generation: u64,
}

impl VoicePanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The voice choices, once the core has shown them.
    #[must_use]
    pub const fn shown(&self) -> Option<&VoiceVm> {
        self.shown.as_ref()
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl VoiceView for VoicePanel {
    fn show_voice(&mut self, voice: &VoiceVm) {
        self.shown = Some(voice.clone());
        self.generation = self.generation.wrapping_add(1);
    }
}

/// The camera effect as the core last showed it.
#[derive(Debug, Default)]
pub struct CameraEffectsPanel {
    shown: Option<CameraEffectVm>,
    /// Bumped on every show, so a view redraws only when something changed.
    generation: u64,
}

impl CameraEffectsPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The camera effect, once the core has shown it.
    #[must_use]
    pub const fn shown(&self) -> Option<&CameraEffectVm> {
        self.shown.as_ref()
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl CameraEffectsView for CameraEffectsPanel {
    fn show_camera_effects(&mut self, effects: &CameraEffectVm) {
        self.shown = Some(effects.clone());
        self.generation = self.generation.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use photon_api::camera_effects::{CameraEffect, CameraEffectPrefs};
    use photon_api::voice::{VoicePrefs, VoiceStages};

    use super::*;

    #[test]
    fn each_show_is_kept_and_bumps_the_generation() {
        let mut voice = VoicePanel::new();
        assert!(voice.shown().is_none());
        let vm = VoiceVm {
            prefs: VoicePrefs::default(),
            in_effect: VoiceStages::default(),
            upstream: None,
            added_delay: photon_api::Millis(10),
            level: None,
            failed_stage: None,
            testing: true,
            talking: false,
        };
        voice.show_voice(&vm);
        assert_eq!(voice.shown(), Some(&vm));
        assert_eq!(voice.generation(), 1);

        let mut camera = CameraEffectsPanel::new();
        let vm = CameraEffectVm {
            prefs: CameraEffectPrefs::default(),
            in_effect: CameraEffect::Off,
            upstream: None,
            running: None,
            backgrounds: std::sync::Arc::from([]),
        };
        camera.show_camera_effects(&vm);
        camera.show_camera_effects(&vm);
        assert_eq!(camera.shown(), Some(&vm));
        assert_eq!(camera.generation(), 2);
    }
}
