//! The Bevy GUI's keymap behind the contract (spec 016 step 13).
//!
//! It keeps the snapshot the core last handed over. The shortcut systems still read the
//! [`super::Keymap`] resource until the core pushes keymap changes to the GUI (task T040a);
//! this panel is where they will read the core's view-model from.

use photon_api::frontend::KeymapView;
use photon_api::keymap::KeymapVm;

/// The Bevy GUI's keymap view.
#[derive(Debug, Default)]
pub struct KeymapPanel {
    shown: KeymapVm,
}

impl KeymapPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The snapshot the core last handed over.
    #[must_use]
    pub const fn shown(&self) -> &KeymapVm {
        &self.shown
    }
}

impl KeymapView for KeymapPanel {
    fn show_keymap(&mut self, keymap: &KeymapVm) {
        self.shown = keymap.clone();
    }
}
