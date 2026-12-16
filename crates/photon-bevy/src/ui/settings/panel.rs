//! The Bevy GUI's settings pages behind the contract (spec 016).
//!
//! It keeps the pages the core last handed over; the screen draws from them and sends the
//! user's changes to the core.

use photon_api::frontend::SettingsView;
use photon_api::settings::{Page, SettingsVm};

/// The Bevy GUI's settings view.
#[derive(Debug, Default)]
pub struct SettingsPanel {
    shown: SettingsVm,
    /// Bumped on every snapshot, so a system notices one without Bevy change detection.
    generation: u64,
}

impl SettingsPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The pages in the order the screen lists them.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.shown.pages
    }

    /// The page called `id`.
    #[must_use]
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages().iter().find(|page| page.info.id == id)
    }

    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl SettingsView for SettingsPanel {
    fn show_settings(&mut self, settings: &SettingsVm) {
        self.shown = settings.clone();
        self.generation = self.generation.wrapping_add(1);
    }
}
