//! Closing the open room, from its menu in the list (B91).

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Show no room until the user picks one.
    pub(super) fn close_room(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("close ignored: nobody is signed in");
            return Task::none();
        };
        self.core.close_room_menu();
        if self.core.close_room(session).is_none() {
            self.refresh();
            return Task::none();
        }
        let side = self.take_room_away();
        self.drain();
        self.refresh();
        side
    }

    /// Take what belongs to the open room out of the main window, as the core shows none now.
    pub(super) fn take_room_away(&mut self) -> Task<Message> {
        self.gui.open_room = None;
        self.gui.composer.close();
        self.close_side().unwrap_or_else(Task::none)
    }
}
