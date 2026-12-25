//! The emoji picker card: open it for a message, list what a search finds, react with a pick.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::emoji_picker;
use crate::emoji_picker::EmojiPickerArea;
use crate::emoji_picker::EmojiPickerMsg;
use crate::emoji_picker::PickerRequest;
use crate::send_files::At;
use crate::timeline::TimelineMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open the picker of window `at` to react to `event`, listing every emoji, with the search
    /// focused.
    pub(super) fn open_emoji_picker(&mut self, at: At, event: EventId) -> Task<Message> {
        tracing::info!("opening the emoji picker");
        let listed = self.core.emoji("");
        self.picker_at(at).open(event, listed);
        iced::widget::operation::focus(emoji_picker::SEARCH_ID)
    }

    const fn picker_at(&mut self, at: At) -> &mut EmojiPickerArea {
        match at {
            At::Main => &mut self.gui.emoji,
            At::Window(which) => &mut self.gui.own_window(which).reactions,
        }
    }

    /// Offer the reactions the core says are used most lately in the messages' action bars.
    pub(super) fn offer_quick_reactions(&mut self) {
        self.gui.timeline_area().quick = Some(self.core.quick_reactions());
    }

    /// Act on the emoji picker card of window `at`: list what a search finds, or react with
    /// the pick.
    pub(super) fn pick_emoji(&mut self, at: At, message: EmojiPickerMsg) -> Task<Message> {
        match self.picker_at(at).update(message) {
            None => Task::none(),
            Some(PickerRequest::Search(query)) => {
                let listed = self.core.emoji(&query);
                self.picker_at(at).show(listed);
                Task::none()
            }
            Some(PickerRequest::React { event, glyph }) => {
                self.timeline_message(TimelineMsg::React {
                    event,
                    key: glyph,
                })
            }
        }
    }
}
