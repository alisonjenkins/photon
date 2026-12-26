//! Emoji typed by name in the composer: offer what a `:name` matches, put a pick in the draft,
//! and turn a closed `:name:` into its emoji.

use iced::Task;
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::emoji::EmojiPick;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::send_files::At;
use crate::thread_window::OwnWindow;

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
    pub(super) fn suggest_emoji(&mut self) -> Task<Message> {
        let composer = self.gui.composer_area();
        let Some(draft) = composer.draft().cloned() else {
            return Task::none();
        };
        let (text, caret) = (composer.text(), composer.caret());
        let list = self.core.suggest_emoji(&draft, &text, caret);
        self.gui.emoji_suggestions.show(&draft, list);
        Task::batch([
            self.read_image_packs(&draft, &text, caret),
            self.load_pictures(),
        ])
    }

    /// Read the custom emoji that can be used in `draft`, if a name of one may be starting.
    pub(super) fn read_image_packs(&self, draft: &DraftId, text: &str, caret: usize) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let read = self.core.read_image_packs(session, draft, text, caret);
        let draft = draft.clone();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, move |()| Message::ImagePacksRead(draft))
        })
    }

    /// The custom emoji for `draft` were read: offer them wherever it is being written.
    pub(super) fn image_packs_read(&mut self, draft: &DraftId) -> Task<Message> {
        let main = if self.gui.composer_area().draft() == Some(draft) {
            self.suggest_emoji()
        } else {
            Task::none()
        };
        let windows = [OwnWindow::Room, OwnWindow::Thread].map(|which| {
            if self.gui.own_window_ref(which).composer.draft() == Some(draft) {
                self.suggest_in_window(which)
            } else {
                Task::none()
            }
        });
        Task::batch([main, Task::batch(windows), self.show_packs_read(draft)])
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
        self.put_pick(At::Main, &draft, &pick);
        let caret = self.gui.composer_area().caret();
        Task::batch([
            // A click on a row took the focus; writing goes on in the field.
            iced::widget::operation::focus(composer::FIELD_ID),
            self.typing(),
            self.mention_caret(draft, caret),
        ])
    }

    /// Put `pick` in `draft`, which the field of window `at` shows.
    pub(super) fn put_pick(&mut self, at: At, draft: &DraftId, pick: &EmojiPick) {
        if pick.custom.is_some() {
            if let Some(put) = self.core.pick_custom_emoji(draft, pick) {
                self.drafts_changed = true;
                self.composer_at(at).apply_pick(&put);
                self.show_everywhere(draft);
            }
            return;
        }
        match at {
            At::Main => self.put_emoji(pick),
            At::Window(which) => self.put_emoji_in_window(which, pick),
        }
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
