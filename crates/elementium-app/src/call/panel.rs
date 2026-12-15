//! The Bevy GUI's call area behind the contract (spec 016 step 11).
//!
//! It keeps the snapshot the core last handed over. The call bar and the stage still draw from
//! [`super::CallStatus`] and the owner task's resources until the owner task moves into the
//! core; this panel is where they will read the core's view-model from.

use photon_api::calls::CallVm;
use photon_api::frames::FrameSink;
use photon_api::frontend::{CallView, NotYetMoved, Unsupported};

/// The Bevy GUI's call view.
#[derive(Debug, Default)]
pub struct CallPanel {
    shown: CallVm,
    /// The tiles still upload their own pictures until they show them through the contract.
    frames: Unsupported<NotYetMoved>,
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
}

impl CallView for CallPanel {
    fn show_call(&mut self, call: &CallVm) {
        self.shown = call.clone();
    }

    fn frames(&mut self) -> &mut impl FrameSink {
        &mut self.frames
    }
}
