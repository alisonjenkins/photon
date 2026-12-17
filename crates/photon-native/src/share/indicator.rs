//! The what's-being-shared indicator (FR-020).
//!
//! The model, [`ShareIndicator`], lives in the core. [`ShareIndicatorState`] holds it on screen
//! and gates audio on it having been shown. The Bevy app wraps the state in a resource.

pub use photon_core::call::indicator::{AudioIndicator, ShareIndicator, VideoIndicator};

/// The indicator on screen, if a share is starting or active.
#[derive(Debug, Default)]
pub struct ShareIndicatorState {
    shown: Option<ShareIndicator>,
}

impl ShareIndicatorState {
    /// Put `indicator` on screen. Share audio may publish from now on.
    pub fn show(&mut self, indicator: ShareIndicator) {
        self.shown = Some(indicator);
    }

    /// Take the indicator down when the share ends.
    pub fn clear(&mut self) {
        self.shown = None;
    }

    /// The share's audio stopped while its picture goes on: stop promising it.
    pub fn audio_ended(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.audio = AudioIndicator::None;
        }
    }

    #[must_use]
    pub const fn current(&self) -> Option<&ShareIndicator> {
        self.shown.as_ref()
    }

    /// Share audio may be published only once the user has been told its scope.
    #[must_use]
    pub const fn audio_may_publish(&self) -> bool {
        self.shown.is_some()
    }
}
