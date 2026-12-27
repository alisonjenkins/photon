//! The user's own text shortcuts: a short word in the composer turns into its longer text as
//! the word ends.

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::PhotonCore;

use super::Shell;
use crate::thread_window::OwnWindow;

/// `action` types a character that may end a word. Pasted text does not, so it stays as it was
/// written.
pub(super) const fn ends_a_word(action: &Action) -> bool {
    matches!(action, Action::Edit(Edit::Insert(letter)) if letter.is_ascii_punctuation() || *letter == ' ')
}

impl<C: PhotonCore> Shell<C> {
    /// A word just ended in the composer: write it in full, if it is a shortcut.
    pub(super) fn write_in_full(&mut self) {
        let composer = self.gui.composer_area();
        let put = self.core.longer_text(&composer.text(), composer.caret());
        if let Some(put) = put {
            tracing::info!("a text shortcut was written in full");
            let edits = composer.replace(put.start, put.end, &put.text);
            self.apply_draft_edits(edits);
        }
    }

    /// As [`Self::write_in_full`], in the field of a window of its own.
    pub(super) fn write_in_full_in_window(&mut self, which: OwnWindow) {
        let composer = &self.gui.own_window_ref(which).composer;
        let put = self.core.longer_text(&composer.text(), composer.caret());
        if let Some(put) = put {
            tracing::info!("a text shortcut was written in full in a window of its own");
            let composer = &mut self.gui.own_window(which).composer;
            let edits = composer.replace(put.start, put.end, &put.text);
            self.edit_window_draft(which, edits);
        }
    }
}
