//! Asking the core to send a message whose send failed again, or to drop it, or to call off one
//! that is still on its way.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UnsentId;
use photon_text::tr;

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
                failed: tr!("Sending the message again failed. The log has details."),
                result,
            }
        })
    }

    pub(super) fn cancel_send(&mut self, message: &UnsentId) -> Task<Message> {
        self.drop_queued(message, tr!("The message has already been sent."))
    }

    pub(super) fn delete_unsent(&mut self, message: &UnsentId) -> Task<Message> {
        self.drop_queued(message, tr!("Deleting the message failed. The log has details."))
    }

    /// Take `message` out of the queue; `failed` is shown when that cannot be done.
    fn drop_queued(&mut self, message: &UnsentId, failed: &'static str) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("delete ignored: nobody is signed in");
            return Task::none();
        };
        self.notice = None;
        tracing::info!("deleting an unsent message");
        Task::perform(self.core.delete_unsent(session, message), move |result| {
            Message::TimelineActed { failed, result }
        })
    }
}
