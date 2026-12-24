//! Asking the core again for the key of a message that will not decrypt.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::unreadable::UnreadableMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn unreadable(&mut self, message: UnreadableMsg) -> Task<Message> {
        match message {
            UnreadableMsg::Ask(event) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                self.notice = None;
                tracing::info!("asking again for a message's key");
                self.core
                    .ask_for_key(session, &event)
                    .map_or_else(Task::none, |asking| {
                        Task::perform(asking, |answer| {
                            Message::Unreadable(UnreadableMsg::Answered(answer))
                        })
                    })
            }
            UnreadableMsg::Answered(answer) => {
                self.notice = answer.message();
                self.drain();
                self.refresh();
                Task::none()
            }
        }
    }
}
