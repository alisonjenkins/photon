//! Looking for people as a search field is typed in.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Look for `typed`. The core publishes who it finds, which wakes the shell to draw them.
    pub(super) fn find_people(&mut self, typed: &str) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let search = self.core.find_people(session, typed);
        self.refresh();
        search.map_or_else(Task::none, |search| Task::future(search).discard())
    }
}
