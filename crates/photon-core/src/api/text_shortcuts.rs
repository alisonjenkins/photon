//! [`TextShortcutsApi`](photon_api) for [`Core`].

use photon_api::text_shortcuts::LongerText;
use photon_api::text_shortcuts::TextShortcutsApi;

use crate::Core;
use crate::text_shortcuts::TextShortcuts;

impl<P> TextShortcutsApi for Core<P> {
    fn longer_text(&self, text: &str, caret: usize) -> Option<LongerText> {
        self.settings.value::<TextShortcuts>()?.longer(text, caret)
    }
}

impl<P> Core<P> {
    /// Offer the settings of text shortcuts, for a GUI that asks for
    /// [`TextShortcutsApi::longer_text`].
    pub fn offer_text_shortcuts(&self) {
        self.settings.register::<TextShortcuts>();
    }
}
