//! The microphone's processing and the camera's background effect (spec 020).
//!
//! They are kept as the core last showed them, for the call's microphone and camera menus.
//! The Voice and Camera pages themselves are drawn by the settings area from the core's pages.

use photon_api::camera_effects::CameraEffectVm;
use photon_api::frontend::CameraEffectsView;
use photon_api::frontend::VoiceView;
use photon_api::voice::VoiceVm;

/// The voice choices as the core last showed them.
#[derive(Debug, Default)]
pub struct VoiceArea {
    shown: Option<VoiceVm>,
}

impl VoiceArea {
    /// The voice choices, once the core has shown them.
    #[must_use]
    pub const fn shown(&self) -> Option<&VoiceVm> {
        self.shown.as_ref()
    }
}

impl VoiceView for VoiceArea {
    fn show_voice(&mut self, voice: &VoiceVm) {
        self.shown = Some(voice.clone());
    }
}

/// The camera effect as the core last showed it.
#[derive(Debug, Default)]
pub struct CameraEffectsArea {
    shown: Option<CameraEffectVm>,
}

impl CameraEffectsArea {
    /// The camera effect, once the core has shown it.
    #[must_use]
    pub const fn shown(&self) -> Option<&CameraEffectVm> {
        self.shown.as_ref()
    }
}

impl CameraEffectsView for CameraEffectsArea {
    fn show_camera_effects(&mut self, effects: &CameraEffectVm) {
        self.shown = Some(effects.clone());
    }
}
