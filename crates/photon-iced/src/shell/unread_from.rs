//! Marking the open room unread from one of its messages.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

/// What the shell says when the room was not marked unread.
pub const NOT_MARKED_UNREAD: &str = "The room could not be marked unread.";

impl<C: PhotonCore> Shell<C> {
    pub(super) fn mark_unread_from(&mut self, event: &EventId) -> Task<Message> {
        self.gui.timeline_area().close_actions();
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("mark ignored: nobody is signed in");
            return Task::none();
        };
        let Some(marking) = self.core.mark_unread_from(session, event) else {
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, "marking the room unread from a message");
        Task::perform(marking, Message::MarkedUnread)
    }

    pub(super) fn marked_unread(&mut self, taken: bool) -> Task<Message> {
        if !taken {
            self.notice = Some(NOT_MARKED_UNREAD);
        }
        self.refresh();
        self.place_line()
    }
}
