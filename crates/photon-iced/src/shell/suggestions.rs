//! The composer's suggestion lists: the keys the field hands to the one that is open.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::commands::CommandMsg;
use crate::emoji_suggestions::EmojiSuggestionMsg;
use crate::mentions::MentionMsg;
use crate::spelling::SpellingMsg;
use crate::suggestions::SuggestionKey;

impl<C: PhotonCore> Shell<C> {
    /// Pass `key` to the open suggestion list. With none open it does nothing.
    pub(super) fn suggestion(&mut self, key: SuggestionKey) -> Task<Message> {
        // Only one is ever open: a `/name`, a `:name`, an `@name` and a misspelled
        // word cannot share a caret.
        if self.gui.commands.is_open(self.gui.composer.draft()) {
            return self.command(match key {
                SuggestionKey::Accept => CommandMsg::PickHighlighted,
                SuggestionKey::Dismiss => CommandMsg::Dismiss,
                SuggestionKey::Next => CommandMsg::Down,
                SuggestionKey::Previous => CommandMsg::Up,
            });
        }
        if self
            .gui
            .emoji_suggestions
            .is_open(self.gui.composer.draft())
        {
            return self.emoji_suggestion(match key {
                SuggestionKey::Accept => EmojiSuggestionMsg::PickHighlighted,
                SuggestionKey::Dismiss => EmojiSuggestionMsg::Dismiss,
                SuggestionKey::Next => EmojiSuggestionMsg::Down,
                SuggestionKey::Previous => EmojiSuggestionMsg::Up,
            });
        }
        if self.gui.spelling.is_open(self.gui.composer.draft()) {
            return self.spelling(match key {
                SuggestionKey::Accept => SpellingMsg::PickHighlighted,
                SuggestionKey::Dismiss => SpellingMsg::Dismiss,
                SuggestionKey::Next => SpellingMsg::Down,
                SuggestionKey::Previous => SpellingMsg::Up,
            });
        }
        self.pick_mention(match key {
            SuggestionKey::Accept => MentionMsg::PickHighlighted,
            SuggestionKey::Dismiss => MentionMsg::Dismiss,
            SuggestionKey::Next => MentionMsg::Down,
            SuggestionKey::Previous => MentionMsg::Up,
        })
    }
}
