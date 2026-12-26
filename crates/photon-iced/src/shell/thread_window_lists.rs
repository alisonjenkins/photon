//! The lists over the field of a window of its own: people to mention, and emoji by name.
//!
//! The core has one mention list, for the draft whose caret moved last. Each window's picker
//! shows it only when that is its own draft.

use iced::Task;
use iced::widget::operation;
use photon_api::PhotonCore;
use photon_api::emoji::EmojiPick;

use super::Held;
use super::Message;
use super::Shell;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::mentions::MentionMsg;
use crate::suggestions::SuggestionKey;
use crate::thread_window::OwnWindow;

impl<C: PhotonCore> Shell<C> {
    /// The window's text or caret changed: offer what is being typed there.
    pub(super) fn suggest_in_window(&mut self, which: OwnWindow) -> Task<Message> {
        let window = self.gui.own_window(which);
        let Some(draft) = window.composer.draft().cloned() else {
            return Task::none();
        };
        let caret = window.composer.caret();
        let text = window.composer.text();
        let list = self.core.suggest_emoji(&draft, &text, caret);
        window.emoji.show(&draft, list);
        let emoji = Task::batch([
            self.read_image_packs(&draft, &text, caret),
            self.load_pictures(),
        ]);
        let Held::SignedIn(session) = &self.session else {
            return emoji;
        };
        let read = self.core.mention_caret(session, &draft, caret);
        self.shown.reshow_mentions();
        self.refresh();
        let people = read.map_or_else(Task::none, |read| {
            Task::perform(read, |()| Message::CoreChanged)
        });
        Task::batch([emoji, people])
    }

    /// A `:` was just typed in the window: if it closes a name, put the emoji over it.
    pub(super) fn finish_emoji_in_window(&mut self, which: OwnWindow) {
        let composer = &self.gui.own_window_ref(which).composer;
        let pick = self.core.finish_emoji(&composer.text(), composer.caret());
        if let Some(pick) = pick {
            tracing::info!("emoji typed by name in a window of its own");
            self.put_emoji_in_window(which, &pick);
        }
    }

    /// Pass `key` to the window's open list. With none open it does nothing.
    pub(super) fn suggestion_in_window(&mut self, which: OwnWindow, key: SuggestionKey) -> Task<Message> {
        let window = self.gui.own_window_ref(which);
        if window.emoji.is_open(window.composer.draft()) {
            return self.pick_emoji_in_window(which, match key {
                SuggestionKey::Accept => EmojiSuggestionMsg::PickHighlighted,
                SuggestionKey::Dismiss => EmojiSuggestionMsg::Dismiss,
                SuggestionKey::Next => EmojiSuggestionMsg::Down,
                SuggestionKey::Previous => EmojiSuggestionMsg::Up,
            });
        }
        self.pick_mention_in_window(which, match key {
            SuggestionKey::Accept => MentionMsg::PickHighlighted,
            SuggestionKey::Dismiss => MentionMsg::Dismiss,
            SuggestionKey::Next => MentionMsg::Down,
            SuggestionKey::Previous => MentionMsg::Up,
        })
    }

    /// Act on the window's emoji list, and put any pick in the draft it was made for.
    pub(super) fn pick_emoji_in_window(&mut self, which: OwnWindow, message: EmojiSuggestionMsg) -> Task<Message> {
        let window = self.gui.own_window(which);
        let Some((draft, pick)) = window.emoji.update(message) else {
            return Task::none();
        };
        if window.composer.draft() != Some(&draft) {
            tracing::warn!("emoji pick dropped: the window shows something else");
            return Task::none();
        }
        tracing::info!("emoji picked in a window of its own");
        if pick.custom.is_none() {
            self.put_emoji_in_window(which, &pick);
        } else if let Some(put) = self.core.pick_custom_emoji(&draft, &pick) {
            self.drafts_changed = true;
            self.gui.own_window(which).composer.apply_pick(&put);
            self.show_everywhere(&draft);
        }
        // A click on a row took the focus; writing goes on in the field.
        Task::batch([operation::focus(which.field_id()), self.suggest_in_window(which)])
    }

    /// Hand a message to the window's list of names, and any pick it makes to the core.
    pub(super) fn pick_mention_in_window(&mut self, which: OwnWindow, message: MentionMsg) -> Task<Message> {
        let window = self.gui.own_window(which);
        let Some((draft, target)) = window.mentions.update(message) else {
            return Task::none();
        };
        if let Some(pick) = self.core.pick_mention(&draft, &target) {
            tracing::info!("mention picked in a window of its own");
            self.drafts_changed = true;
            window.mentions.picked(pick);
            if let Some(pick) = window.mentions.take_pick() {
                window.composer.apply_pick(&pick);
            }
            self.show_everywhere(&draft);
        } else {
            tracing::warn!("mention pick refused: the list changed under it");
        }
        self.refresh();
        operation::focus(which.field_id())
    }

    /// Put `pick` in the window's field and the core's draft.
    fn put_emoji_in_window(&mut self, which: OwnWindow, pick: &EmojiPick) {
        let composer = &mut self.gui.own_window(which).composer;
        let edits = composer.replace(pick.start, pick.end, &pick.text);
        self.edit_window_draft(which, edits);
    }
}
