//! One's own presence: picking it from one's own card.

use iced::Task;
use photon_api::PhotonCore;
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
}
