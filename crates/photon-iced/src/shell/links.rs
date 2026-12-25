//! Links in messages: open a pressed one, and copy one to a message or a room.

use std::sync::Arc;

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::links::LinkGo;
use photon_api::links::PermalinkFailed;
use photon_text::tr;

use super::Message;
use super::Shell;
use crate::link_warning::LinkWarningMsg;

/// What the shell says when a pressed link is not one Photon opens.
pub const LINK_REFUSED: &str = "That link can't be opened.";
/// What the shell says when the system would not open a link.
pub const LINK_NOT_OPENED: &str = "The link could not be opened. The log has details.";
/// What the shell says when no permalink could be made.
pub const PERMALINK_FAILED: &str = "The link could not be made. The log has details.";

impl<C: PhotonCore> Shell<C> {
    /// Open a pressed link: a room this account is in opens here, another room is looked up
    /// to join, a person's card shows, a bot's command goes in the composer, and anything else
    /// safe opens outside.
    pub(super) fn open_link(&mut self, href: &str) -> Task<Message> {
        match self.core.classify_link(href) {
            None => {
                self.notice = Some(tr(LINK_REFUSED));
                Task::none()
            }
            Some(LinkGo::Room {
                room,
                event: Some(event),
            }) => self.show_message(room, &event),
            Some(LinkGo::Room { room, event: None }) => self.open_room(room),
            Some(LinkGo::Call(room)) => self.open_call_link(&room),
            Some(LinkGo::Join(href)) => self.join_link(&href),
            Some(LinkGo::Person(user)) => self.open_profile(user),
            Some(LinkGo::Write(command)) => self.write_command(&command),
            Some(LinkGo::Outside(href)) => {
                if let Err(error) = (self.open_link)(&href) {
                    tracing::warn!(%error, "link not opened");
                    self.notice = Some(tr(LINK_NOT_OPENED));
                }
                Task::none()
            }
        }
    }

    /// Ask about a link that is not what it says, and open it if the user still wants to.
    pub(super) fn link_warning(&mut self, message: LinkWarningMsg) -> Task<Message> {
        match message {
            LinkWarningMsg::Ask { href, says } => {
                tracing::info!("a link names another site than it opens; asking");
                self.gui.link_warning.ask(href, says);
                Task::none()
            }
            LinkWarningMsg::Close => {
                self.gui.link_warning.close();
                Task::none()
            }
            LinkWarningMsg::Open => self
                .gui
                .link_warning
                .close()
                .map_or_else(Task::none, |href| self.open_link(&href)),
        }
    }

    /// Ask the core for `event`'s permalink, to put on the clipboard.
    pub(super) fn copy_permalink(&self, room: &RoomId, event: &EventId) -> Task<Message> {
        tracing::info!("copying a permalink");
        Task::perform(
            self.core.copy_permalink(room, event),
            Message::PermalinkMade,
        )
    }

    /// Ask the core for a link to `room`, to put on the clipboard.
    pub(super) fn copy_room_link(&self, room: &RoomId) -> Task<Message> {
        tracing::info!("copying a link to a room");
        Task::perform(self.core.copy_room_link(room), Message::PermalinkMade)
    }

    /// Put a made permalink on the clipboard, or say why there is none.
    pub(super) fn permalink_made(
        &mut self,
        made: Result<Arc<str>, PermalinkFailed>,
    ) -> Task<Message> {
        match made {
            Ok(link) => {
                self.notice = None;
                iced::clipboard::write(link.to_string()).discard()
            }
            Err(failure) => {
                tracing::warn!(?failure, "permalink not made");
                self.notice = Some(tr(PERMALINK_FAILED));
                Task::none()
            }
        }
    }
}
