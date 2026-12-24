//! Who in the call is verified.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Follow who is in the call, and look up what is known about them.
    pub(super) fn poll_call_trust(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_call_trust(session)
            .map_or_else(Task::none, |look| Task::perform(look, |()| Message::Done))
    }
}
