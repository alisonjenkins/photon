//! Moderating the person whose profile card is open.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;
use crate::moderation::ModerationMsg;

impl<C: PhotonCore> Shell<C> {
    /// Ask, answer or finish a step about the person on the card.
    pub(super) fn moderate(&mut self, message: ModerationMsg) -> Task<Message> {
        let task = match message {
            ModerationMsg::Read | ModerationMsg::Done => Task::none(),
            ModerationMsg::Ask(step) => {
                self.core.ask_moderation(step);
                Task::none()
            }
            ModerationMsg::Reason(reason) => {
                self.gui.profile_area_mut().moderation.type_reason(reason);
                Task::none()
            }
            ModerationMsg::Confirm => self.confirm_moderation(),
            ModerationMsg::Drop => {
                self.core.drop_moderation();
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Look up `user`'s place in `room`, for the card that just opened from it.
    pub(super) fn open_moderation(&self, room: RoomId, user: UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .open_moderation(session, room, user)
            .map_or_else(Task::none, |read| {
                Task::perform(read, |()| Message::Moderation(ModerationMsg::Read))
            })
    }

    fn confirm_moderation(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("moderation ignored: nobody is signed in");
            return Task::none();
        };
        let reason = self.gui.profile_area().moderation.reason();
        self.core
            .confirm_moderation(session, reason)
            .map_or_else(Task::none, |step| {
                tracing::info!("moderating someone");
                Task::perform(step, |()| Message::Moderation(ModerationMsg::Done))
            })
    }
}
