//! Moderating the person whose profile card is open.

use iced::Subscription;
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
            ModerationMsg::Read => Task::none(),
            ModerationMsg::Done | ModerationMsg::Looked => {
                self.timeout_check = self.core.next_timeout();
                Task::none()
            }
            ModerationMsg::Look => self.end_timeouts(),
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

    /// Ask whom the user timed out.
    pub(super) fn read_timeouts(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_timeouts(session), |()| {
            Message::Moderation(ModerationMsg::Looked)
        })
    }

    fn end_timeouts(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            self.timeout_check = None;
            return Task::none();
        };
        Task::perform(self.core.end_timeouts(session), |()| {
            Message::Moderation(ModerationMsg::Looked)
        })
    }

    /// Wakes the shell when a timeout may be over, and not at all while nobody is timed out.
    pub(super) fn timeouts_due(&self) -> Subscription<Message> {
        self.timeout_check.map_or_else(Subscription::none, |wait| {
            iced::time::every(wait).map(|_| Message::Moderation(ModerationMsg::Look))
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
