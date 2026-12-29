//! One's own presence, picked from one's own card, and waiting for someone else's.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;
use photon_api::profiles::PresenceChoice;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Pick one's own presence. Do Not Disturb silences Photon at once; the task sends the
    /// choice to the server, and the picker shows how that went once it ends.
    pub(super) fn set_presence(&mut self, choice: PresenceChoice) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("presence ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(choice = choice.label(), "setting own presence");
        let send = self.core.set_presence(session, choice);
        self.refresh();
        Task::perform(send, |()| Message::CoreChanged)
    }

    /// Wait for `user` to come online, or stop. The core says so with a notice; the task only
    /// keeps the wait going.
    pub(super) fn tell_when_online(&mut self, user: UserId, on: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("wait ignored: nobody is signed in");
            return Task::none();
        };
        let wait = self.core.tell_when_online(session, user, on);
        self.refresh();
        wait.map_or_else(Task::none, |wait| {
            Task::perform(wait, |()| Message::CoreChanged)
        })
    }

    /// Read one's own name and picture, for the foot of the rail.
    pub(super) fn read_me(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_me(session), |()| Message::CoreChanged)
    }
}
