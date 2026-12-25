//! The friends list, and adding someone to it from their profile card.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;
use crate::friends::FriendsMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn friends(&mut self, message: FriendsMsg) -> Task<Message> {
        let task = match message {
            FriendsMsg::Open => self.open_friends(),
            FriendsMsg::Close => {
                self.core.close_friends();
                Task::none()
            }
            FriendsMsg::Add(user) => self.set_friend(user, true),
            FriendsMsg::Remove(user) => self.set_friend(user, false),
            FriendsMsg::Chat(user) => self.chat_with_friend(&user),
            FriendsMsg::ChatReady(made) => {
                if made.is_ok() {
                    self.core.close_friends();
                }
                self.dialog_done(made)
            }
            FriendsMsg::Done => Task::none(),
            FriendsMsg::Refreshed => self.friends_refresh(),
        };
        self.refresh();
        task
    }

    fn open_friends(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("friends ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("opening the friends list");
        // How an earlier chat went is not about this list.
        self.core.forget_dialog_results();
        Task::batch([
            Task::perform(self.core.open_friends(session), |()| {
                Message::Friends(FriendsMsg::Done)
            }),
            self.friends_refresh(),
        ])
    }

    /// Ask for the presences again in a while. The core hands out one refresh at a time and none
    /// once the list closes, so at most one chain runs and it ends with the list.
    fn friends_refresh(&self) -> Task<Message> {
        self.core
            .friends_refresh()
            .map_or_else(Task::none, |refresh| {
                Task::perform(refresh, |()| Message::Friends(FriendsMsg::Refreshed))
            })
    }

    /// Ask who is a friend, for the profile card about to show it: another device may have
    /// changed it.
    pub(super) fn read_friends(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_friends(session), |()| {
            Message::Friends(FriendsMsg::Done)
        })
    }

    fn set_friend(&self, user: UserId, friend: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("changing a friend ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(friend, "changing who is a friend");
        self.core
            .set_friend(session, user, friend)
            .map_or_else(Task::none, |change| {
                Task::perform(change, |()| Message::Friends(FriendsMsg::Done))
            })
    }

    fn chat_with_friend(&self, user: &UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("chat ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("opening the chat with a friend");
        Task::perform(self.core.start_dm(session, user.to_string()), |made| {
            Message::Friends(FriendsMsg::ChatReady(made))
        })
    }
}
