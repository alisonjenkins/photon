//! Emoji typed by name in the composer: offer what a `:name` matches, put a pick in the draft,
//! and turn a closed `:name:` into its emoji.

use iced::Task;
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::PhotonCore;
use photon_api::emoji::EmojiPick;

use super::Message;
use super::Shell;
use crate::composer;
use crate::emoji_suggestions::EmojiSuggestionMsg;

/// `action` types the `:` that may close a name. A pasted one does not, so pasted text stays as
/// it was written.
pub(super) const fn types_colon(action: &Action) -> bool {
    matches!(action, Action::Edit(Edit::Insert(':')))
}

impl<C: PhotonCore> Shell<C> {
    /// A `:` was just typed in the composer: if it closes a name, put the emoji over it.
    pub(super) fn finish_emoji(&mut self) {
        let composer = self.gui.composer_area();
        let pick = self.core.finish_emoji(&composer.text(), composer.caret());
        if let Some(pick) = pick {
            tracing::info!("emoji typed by name");
            self.put_emoji(&pick);
        }
    }

    /// The composer's text or caret changed: offer the emoji the name typed there matches.
    pub(super) fn suggest_emoji(&mut self) {
        let composer = self.gui.composer_area();
        let Some(draft) = composer.draft().cloned() else {
            return;
        };
        let list = self.core.suggest_emoji(&composer.text(), composer.caret());
        self.gui.emoji_suggestions.show(&draft, list);
    }

    /// Act on the list, and put any pick in the draft it was made for.
    pub(super) fn emoji_suggestion(&mut self, message: EmojiSuggestionMsg) -> Task<Message> {
        let Some((draft, pick)) = self.gui.emoji_suggestions.update(message) else {
            return Task::none();
        };
        if self.gui.composer_area().draft() != Some(&draft) {
            tracing::warn!("emoji pick dropped: the composer shows another draft");
            return Task::none();
        }
        tracing::info!("emoji picked from the list");
        self.put_emoji(&pick);
        let caret = self.gui.composer_area().caret();
        Task::batch([
            // A click on a row took the focus; writing goes on in the field.
            iced::widget::operation::focus(composer::FIELD_ID),
            self.typing(),
            self.mention_caret(draft, caret),
        ])
    }

    /// Put `pick` in the composer and the core's draft.
    fn put_emoji(&mut self, pick: &EmojiPick) {
        let edits = self
            .gui
            .composer_area()
            .replace(pick.start, pick.end, &pick.text);
        self.apply_draft_edits(edits);
    }
}
