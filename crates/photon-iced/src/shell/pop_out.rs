//! Screens, and the call itself in small, in windows of their own: what each window shows,
//! and closing them.

use iced::Element;
use iced::Subscription;
use iced::Task;
use iced::window;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::call_window;

impl<C: PhotonCore> Shell<C> {
    /// What window `id` shows: the screen it was popped out for, the call in small, or else
    /// the main window.
    #[must_use]
    pub fn view_of(&self, id: window::Id) -> Element<'_, Message> {
        if self.gui.call.windows().call() == Some(id) {
            return self.gui.call_window();
        }
        self.gui.call.window_view(id).unwrap_or_else(|| self.view())
    }

    /// The title of window `id`.
    #[must_use]
    pub fn title(&self, id: window::Id) -> String {
        self.gui
            .call
            .window_title(id)
            .unwrap_or_else(|| "Photon (iced)".to_owned())
    }

    /// The focus reaching a window, while the small call window waits for it: see
    /// [`call_window::settings`].
    pub(super) fn held_call_window(&self) -> Subscription<Message> {
        if self.gui.call.windows().call_held() {
            iced::event::listen_with(call_window::focused)
        } else {
            Subscription::none()
        }
    }

    /// A popped-out screen's window and the small call window close alone; the main window
    /// ends the app.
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
