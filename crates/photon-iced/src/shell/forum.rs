//! The open room as a forum: following it, making it one, and getting older posts.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::forum::ForumMsg;
use crate::timeline::TimelineMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn forum(&mut self, message: ForumMsg) -> Task<Message> {
        match message {
            ForumMsg::AsChat(chat) => {
                let room = self.gui.open_room_id().filter(|_| chat).cloned();
                self.gui.forum.show_as_chat(room);
                Task::none()
            }
            ForumMsg::Changed => {
                self.refresh();
                self.follow_forum()
            }
            ForumMsg::Followed(goes_on) => {
                self.refresh();
                if goes_on {
                    self.follow_forum()
                } else {
                    Task::none()
                }
            }
            ForumMsg::More => self.older_posts(),
            ForumMsg::Read => {
                self.refresh();
                Task::none()
            }
            ForumMsg::Set(on) => self.set_forum(on),
            ForumMsg::Tag(tag) => {
                self.gui.forum.show_tag(tag);
                Task::none()
            }
        }
    }

    /// Follow whether the open room is a forum, unless it is followed.
    pub(super) fn follow_forum(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(room) = self.gui.open_room_id() else {
            return Task::none();
        };
        self.core
            .follow_forum(session, room)
            .map_or_else(Task::none, |next| {
                Task::perform(next, |goes_on| Message::Forum(ForumMsg::Followed(goes_on)))
            })
    }

    fn set_forum(&mut self, on: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(changing) = self.core.set_forum(session, on) else {
            tracing::debug!("forum ignored: it may not be changed now");
            return Task::none();
        };
        tracing::info!(on, "changing whether the room is a forum");
        self.refresh();
        Task::perform(changing, |()| Message::Forum(ForumMsg::Changed))
    }

    /// Get the posts answered longer ago, and the room's older messages, which have the posts
    /// nobody answered.
    fn older_posts(&mut self) -> Task<Message> {
        let page = self.core.more_posts();
        self.refresh();
        let page = page.map_or_else(Task::none, |page| {
            Task::perform(page, |()| Message::Forum(ForumMsg::Read))
        });
        let messages = if self.core.timeline().snapshot().at_start {
            Task::none()
        } else {
            self.timeline_message(TimelineMsg::LoadOlder)
        };
        Task::batch([page, messages])
    }
}
