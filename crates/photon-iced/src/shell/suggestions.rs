//! The composer's suggestion lists: the keys the field hands to the one that is open.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::mentions::MentionMsg;
use crate::suggestions::SuggestionKey;

impl<C: PhotonCore> Shell<C> {
    /// Pass `key` to the open suggestion list. With none open it does nothing.
    pub(super) fn suggestion(&mut self, key: SuggestionKey) -> Task<Message> {
        self.pick_mention(match key {
            SuggestionKey::Accept => MentionMsg::PickHighlighted,
            SuggestionKey::Dismiss => MentionMsg::Dismiss,
            SuggestionKey::Next => MentionMsg::Down,
            SuggestionKey::Previous => MentionMsg::Up,
        })
    }
}
