//! Ignoring people, from their profile card or the card of ignored people.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;
use crate::ignore::IgnoreMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn ignore(&mut self, message: IgnoreMsg) -> Task<Message> {
        let task = match message {
            IgnoreMsg::Open => {
                self.ignored_area().set_open(true);
                self.read_ignored()
            }
            IgnoreMsg::Close => {
                self.ignored_area().set_open(false);
                Task::none()
            }
            IgnoreMsg::Ignore(user) => self.set_ignored(user, true),
            IgnoreMsg::Hear(user) => self.set_ignored(user, false),
            IgnoreMsg::Done => Task::none(),
        };
        self.refresh();
        task
    }

    const fn ignored_area(&mut self) -> &mut crate::ignore::IgnoreArea {
        &mut self.gui.profile_area_mut().ignore
    }

    /// Ask who is ignored, for what is about to show it: another device may have changed it.
    pub(super) fn read_ignored(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_ignored(session), |()| {
            Message::Ignore(IgnoreMsg::Done)
        })
    }

    fn set_ignored(&self, user: UserId, ignored: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("ignoring someone ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(ignored, "changing who is ignored");
        self.core
            .set_ignored(session, user, ignored)
            .map_or_else(Task::none, |change| {
                Task::perform(change, |()| Message::Ignore(IgnoreMsg::Done))
            })
    }
}
