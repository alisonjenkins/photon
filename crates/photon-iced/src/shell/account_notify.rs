//! Keeping the account's notification rules on the settings screen.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Run the core's work on the account's notification rules, when it has some.
    pub(super) fn poll_account_notify(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_account_notify(session)
            .map_or_else(Task::none, |work| Task::perform(work, |()| Message::Done))
    }

    /// Mute `user`, or hear of them again, from their profile card.
    pub(super) fn mute_person(&mut self, user: UserId, muted: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("muting someone ignored: nobody is signed in");
            return Task::none();
        };
        self.core.mute_person(session, user, muted);
        self.refresh();
        self.poll_account_notify()
    }
}
