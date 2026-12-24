//! Recording the call from the call bar.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn record_call(&mut self, on: bool) -> Task<Message> {
        self.gui.call_area().close_bar_menu();
        let (Held::SignedIn(session), Some(call)) = (&self.session, &self.joined) else {
            tracing::debug!(on, "recording ignored: no call is up");
            return Task::none();
        };
        let asked = if on {
            self.core.start_recording(session, call)
        } else {
            self.core.stop_recording(session, call)
        };
        Task::perform(asked, |()| Message::CoreChanged)
    }
}
