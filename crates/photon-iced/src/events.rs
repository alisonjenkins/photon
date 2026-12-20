//! The core's one-shot events, held for the shell.
//!
//! The core pushes from whichever thread the change happened on and then wakes the UI; the
//! shell takes what was pushed on its own thread, after the call that caused it or on the
//! wake.

use std::sync::{Mutex, PoisonError};

use photon_api::events::{Event, EventSink};

/// Events the core pushed that the shell has not taken yet.
#[derive(Debug, Default)]
pub struct Inbox(Mutex<Vec<Event>>);

impl Inbox {
    /// Every event pushed since the last take, oldest first.
    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl EventSink for Inbox {
    fn push(&self, event: Event) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }
}

/// What to show when the core asks to save diagnostics.
pub const SAVE_DIAGNOSTICS_NOT_BUILT: &str = "Saving diagnostics is not available in iced yet";
