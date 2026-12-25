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
        if self.is_covered() {
            return self.view();
        }
        if self.gui.call.windows().call() == Some(id) {
            return self.gui.call_window();
        }
        if self.gui.thread_window.id() == Some(id) {
            return self.thread_window_view();
        }
        self.gui.call.window_view(id).unwrap_or_else(|| self.view())
    }

    /// The title of window `id`.
    #[must_use]
    pub fn title(&self, id: window::Id) -> String {
        let thread = &self.gui.thread_window;
        self.gui
            .call
            .window_title(id)
            .or_else(|| (thread.id() == Some(id)).then(|| thread.title()))
            .filter(|_| !self.is_covered())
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

    /// A popped-out screen's window and the small call window close alone. The main window
    /// ends the app, unless the user can bring it back.
    pub(super) fn close_requested(&mut self, id: window::Id) -> Task<Message> {
        tracing::info!(?id, "a window asked to close");
        self.gui
            .call_area()
            .close_requested(id)
            .or_else(|| self.close_thread_window(id))
            .unwrap_or_else(|| self.close_main(id))
    }

    fn close_main(&mut self, id: window::Id) -> Task<Message> {
        if !self.core.stays_when_closed() {
            return self.quit();
        }
        tracing::info!("the main window closed; going on without it");
        self.gui.call_area().clear_main_window();
        let keeping = self.keep_drafts();
        // No window says that it lost the keyboard once it is gone.
        let unfocused = self.window_focused(false);
        Task::batch([keeping, unfocused, window::close(id)])
    }

    /// The main window; `None` while the app goes on without one.
    #[must_use]
    pub fn main_window(&self) -> Option<window::Id> {
        self.gui.call.windows().main()
    }

    /// Open the main window again, or bring it to the front.
    pub(super) fn bring_back(&mut self) -> Task<Message> {
        let main = self.main_window();
        main.map_or_else(|| self.open_main(), window::gain_focus)
    }

    pub(super) fn window_closed(&mut self, id: window::Id) -> Task<Message> {
        self.gui.call_area().window_closed(id);
        // The compositor may take a window without asking.
        let _ = self.close_thread_window(id);
        Task::none()
    }
}
