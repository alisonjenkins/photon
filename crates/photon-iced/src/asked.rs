//! What Photon is asked from outside its window: to come to the front, or to open a link from
//! another app.
//!
//! A second start hands these over (`photon_native::running`), and the first
//! start's own link waits here until the user is signed in.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

pub use photon_native::running::Ask;
use photon_platform::ui_wake;

/// What was asked and not yet done. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct Asks {
    waiting: Arc<Mutex<Vec<Ask>>>,
}

impl Asks {
    /// Have the shell do `ask` on its next wake, and wake it. From any thread.
    pub fn ask(&self, ask: Ask) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ask);
        ui_wake::request();
    }

    /// What was asked since the last take, oldest first.
    #[must_use]
    pub fn take(&self) -> Vec<Ask> {
        std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
