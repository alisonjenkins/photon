//! The Bevy GUI's call area behind the contract (spec 016 step 11).
//!
//! It keeps the snapshot the core last handed over. The call bar and the stage still draw from
//! [`super::CallStatus`] and the owner task's resources until the owner task moves into the
//! core; this panel is where they will read the core's view-model from.

use photon_api::calls::CallVm;
use photon_api::frontend::CallView;

/// The Bevy GUI's call view.
#[derive(Debug, Default)]
pub struct CallPanel {
    shown: CallVm,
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
}
