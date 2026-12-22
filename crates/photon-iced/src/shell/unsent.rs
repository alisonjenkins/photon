//! Asking the core to send a message whose send failed again, or to drop it.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UnsentId;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn retry_send(&mut self, message: &UnsentId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("retry ignored: nobody is signed in");
            return Task::none();
        };
        self.notice = None;
        tracing::info!("sending an unsent message again");
        Task::perform(self.core.retry_send(session, message), |result| {
            Message::TimelineActed {
                failed: "Sending the message again failed. The log has details.",
                result,
            }
        })
    }

    pub(super) fn delete_unsent(&mut self, message: &UnsentId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("delete ignored: nobody is signed in");
            return Task::none();
        };
        self.notice = None;
        tracing::info!("deleting an unsent message");
        Task::perform(self.core.delete_unsent(session, message), |result| {
            Message::TimelineActed {
                failed: "Deleting the message failed. The log has details.",
                result,
            }
        })
    }
}
