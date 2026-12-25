//! Hearing how sync stands, and starting a failed one again.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Have the core read what sync reported, and run the restart it hands back for a failed
    /// one. The core wakes the shell when that ends.
    pub(super) fn poll_sync(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_sync(session)
            .map_or_else(Task::none, |restart| Task::perform(restart, |()| Message::Done))
    }
}
