//! Call state and the call scene (US1).

pub mod controls;
#[cfg(target_os = "linux")]
pub use photon_native::devices;
pub use photon_core::call::diagnostics;
pub mod focused;
#[cfg(target_os = "linux")]
pub mod gpu_import;
pub use photon_core::call::keys;
#[cfg(target_os = "linux")]
pub use photon_core::call::media_pipeline;
pub mod members;
pub mod mic_muted;
#[cfg(target_os = "linux")]
pub use photon_native::native_encoders;
pub mod owner;
pub mod panel;
pub use photon_core::call::participants;
pub mod picture;
pub mod pop_out;
pub mod presence;
pub mod presence_feed;
#[cfg(target_os = "linux")]
pub use photon_native::real;
pub mod remote;
#[cfg(target_os = "linux")]
pub use photon_native::screen;
pub use photon_core::call::session;
pub mod stage;
pub use photon_core::call::state;
pub use photon_native::stream_share;
pub mod tile_frames;
#[cfg(target_os = "linux")]
pub mod tile_gpu;
pub mod tiles;
pub mod unsupported;
#[cfg(target_arch = "wasm32")]
pub mod web;
pub mod zoom;

use bevy::prelude::*;

pub use photon_core::call::status::CallStatus as CoreCallStatus;

/// Asks the owner of the call session to join the call in `room_id`. Leaving, muting and
/// the camera are [`controls::CallControlRequest`]s.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct CallJoinRequested {
    pub room_id: String,
}

/// Registers [`CallJoinRequested`]. Where the call stands is the core's, read through
/// [`owner::CallOwner::call`].
pub struct CallPlugin;

impl Plugin for CallPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CallJoinRequested>();
    }
}
