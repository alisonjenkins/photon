//! Ignoring people, from their profile card or the card of ignored people, and the choices
//! of the privacy settings.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;
use photon_api::show_media::ShowMedia;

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
            IgnoreMsg::Refuse(user) => self.refuse_invites_from(user),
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

    /// Ignore `user` and turn down their invites, then close the card or say what went wrong.
    fn refuse_invites_from(&self, user: UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("refusing invites ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("turning down every invite from one person");
        Task::perform(
            self.core.refuse_invites_from(session, user),
            Message::InviteAnswered,
        )
    }

    /// Ask whether invites are refused, for the privacy page to show.
    pub(super) fn read_invite_block(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_invite_block(session), |()| {
            Message::CoreChanged
        })
    }

    /// Refuse every invite, or take them again.
    pub(super) fn block_invites(&mut self, block: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("blocking invites ignored: nobody is signed in");
            return Task::none();
        };
        let change = self.core.block_invites(session, block);
        self.refresh();
        change.map_or_else(Task::none, |change| {
            Task::perform(change, |()| Message::CoreChanged)
        })
    }

    /// Read which pictures show without asking: from this device, or when `ask` is set, from the
    /// homeserver.
    pub(super) fn read_show_media(&self, ask: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_show_media(session, ask), |()| {
            Message::CoreChanged
        })
    }

    /// Change which pictures show without asking.
    pub(super) fn set_show_media(&mut self, choice: ShowMedia) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("the choice of pictures ignored: nobody is signed in");
            return Task::none();
        };
        let change = self.core.set_show_media(session, choice);
        self.refresh();
        change.map_or_else(Task::none, |change| {
            Task::perform(change, |()| Message::CoreChanged)
        })
    }
}
