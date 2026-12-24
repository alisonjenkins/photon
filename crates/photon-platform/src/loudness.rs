//! Whether everyone in a call is brought to about the same loudness.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The switch, shared by the settings that turn it and the call audio that follows it. Every
/// clone is the same switch, so a running call changes at once. Off until turned on.
#[derive(Debug, Clone, Default)]
pub struct EvenLoudness(Arc<AtomicBool>);

impl EvenLoudness {
    pub fn set(&self, on: bool) {
        self.0.store(on, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
