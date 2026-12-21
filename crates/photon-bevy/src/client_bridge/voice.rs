//! The bridge for spec 020's voice and camera-effect state: [`mirror_voice`] shows each new
//! [`VoiceVm`](photon_api::voice::VoiceVm) and camera effect to the Bevy GUI's panels.

use bevy::prelude::*;
use photon_api::camera_effects::CameraEffectsApi;
use photon_api::frontend::{CameraEffectsView, Frontend, VoiceView};
use photon_api::voice::VoiceApi;

use super::{BridgeSet, ClientHandle};
use crate::frontend::BevyFrontend;

/// The versions of the core's voice and camera-effect state last copied.
#[derive(Resource, Debug, Default)]
struct VoiceMirrored {
    voice: Option<u64>,
    camera: Option<u64>,
}

/// The voice bridge's system, in [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct VoiceBridgePlugin;

impl Plugin for VoiceBridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VoiceMirrored>()
            .add_systems(Update, mirror_voice.in_set(BridgeSet));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_voice(
    client: Res<ClientHandle>,
    mut seen: ResMut<VoiceMirrored>,
    mut gui: ResMut<BevyFrontend>,
) {
    let core = client.core();
    let voice = core.voice();
    if seen.voice != Some(voice.version()) {
        seen.voice = Some(voice.version());
        gui.voice().show_voice(&voice.snapshot());
    }
    let camera = core.camera_effects();
    if seen.camera != Some(camera.version()) {
        seen.camera = Some(camera.version());
        gui.camera_effects().show_camera_effects(&camera.snapshot());
    }
}
