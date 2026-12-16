//! Screen sharing (US2).

use bevy::prelude::*;

pub use photon_native::share::{audio, feed, follow, passthrough, picker, preview, publish, transcode};

pub mod control;
pub mod indicator;
pub mod panel;

/// Registers the share resources and systems. The systems arrive with US2.
pub struct SharePlugin;

impl Plugin for SharePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<indicator::ShareIndicatorState>();
    }
}
