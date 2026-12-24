//! The Bevy GUI's call area behind the contract (spec 016 step 11).
//!
//! It keeps the snapshot the core last handed over. The call bar and the room header draw from
//! it; the stage still draws from the owner task's resources.

use photon_api::call_trust::CallTrustVm;
use photon_api::calls::{CallVm, MissingServerVm};
use photon_api::frames::FrameSink;
use photon_api::frontend::CallView;

use super::tile_frames::TileFrames;

/// The Bevy GUI's call view.
#[derive(Debug, Default)]
pub struct CallPanel {
    shown: CallVm,
    frames: TileFrames,
    /// Counts the snapshots shown, so a system redraws only after a new one.
    generation: u64,
}

impl CallPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The snapshot the core last handed over.
    #[must_use]
    pub const fn shown(&self) -> &CallVm {
        &self.shown
    }

    /// How many snapshots the panel has been shown; changes with each one.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The pictures the core lent for the tiles, for the tiles to take.
    pub const fn tile_frames(&mut self) -> &mut TileFrames {
        &mut self.frames
    }
}

impl CallView for CallPanel {
    fn show_call(&mut self, call: &CallVm) {
        self.shown = call.clone();
        self.generation = self.generation.wrapping_add(1);
    }

    /// Not drawn: Bevy is for VR only, and new flat screens go to the desktop client.
    fn show_missing_servers(&mut self, _: &[MissingServerVm]) {}

    /// Not drawn, as above.
    fn show_call_trust(&mut self, _: &CallTrustVm) {}

    fn frames(&mut self) -> &mut impl FrameSink {
        &mut self.frames
    }
}
