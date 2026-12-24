//! Screens popped out of the call into windows of their own: what each window shows, and
//! closing them.

use iced::Element;
use iced::Task;
use iced::window;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// What window `id` shows: the screen it was popped out for, or else the main window.
    #[must_use]
    pub fn view_of(&self, id: window::Id) -> Element<'_, Message> {
        if self.is_covered() {
            return self.view();
        }
        self.gui.call.window_view(id).unwrap_or_else(|| self.view())
    }

    /// The title of window `id`.
    #[must_use]
    pub fn title(&self, id: window::Id) -> String {
        self.gui
            .call
            .window_title(id)
            .filter(|_| !self.is_covered())
            .unwrap_or_else(|| "Photon (iced)".to_owned())
    }

    /// Only a popped-out screen's window closes alone; the main window ends the app.
    pub(super) fn close_requested(&mut self, id: window::Id) -> Task<Message> {
        tracing::info!(?id, "a window asked to close");
        self.gui
            .call_area()
            .close_requested(id)
            .unwrap_or_else(iced::exit)
    }

    pub(super) fn window_closed(&mut self, id: window::Id) -> Task<Message> {
        self.gui.call_area().window_closed(id);
        Task::none()
    }
}
