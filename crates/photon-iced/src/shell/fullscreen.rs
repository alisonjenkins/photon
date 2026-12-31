//! A watched screen filling a whole window: F11 and Escape, and hiding the controls and the
//! pointer once the mouse rests.

use iced::Size;
use iced::Subscription;
use iced::Task;
use iced::time::Instant;
use iced::window;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::cards;
use crate::panels::PanelMsg;
use crate::window_icon;
use crate::windows::CALM_CHECK;

/// F11 and Escape, from the window they were pressed in, when no widget took them.
#[must_use]
pub fn window_key(
    event: iced::Event,
    status: iced::event::Status,
    id: window::Id,
) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let iced::Event::Keyboard(event) = event else {
        return None;
    };
    if status != iced::event::Status::Ignored {
        return None;
    }
    if matches!(
        event,
        Event::KeyPressed {
            key: Key::Named(Named::F11),
            ..
        }
    ) {
        return Some(Message::Fullscreen(id));
    }
    cards::escape_key(event).map(|_| Message::Escape(id))
}

/// Any pointer or key input in a window, as the time it came.
#[must_use]
// listen_with hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn input_event(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    matches!(
        event,
        iced::Event::Mouse(
            iced::mouse::Event::CursorMoved { .. }
                | iced::mouse::Event::ButtonPressed(_)
                | iced::mouse::Event::WheelScrolled { .. }
        ) | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { .. })
    )
    .then(|| Message::Input(id, Instant::now()))
}

/// Finds the window that was open before the shell: a page has just the one, and it is not for
/// the shell to open.
pub fn find_main() -> Task<Message> {
    window::latest().and_then(|id| window::size(id).map(move |size| Message::MainWindow(id, size)))
}

impl<C: PhotonCore> Shell<C> {
    /// Opens the main window, and remembers it, so a screen can fill it. Asks how the computer
    /// is coloured too, as only a change of that is told.
    pub fn open_main(&mut self) -> Task<Message> {
        let (id, open) = window::open(window::Settings {
            // The shell answers the close request: it ends the app.
            exit_on_close_request: false,
            ..window_icon::settings()
        });
        self.gui.call_area().set_main_window(id);
        Task::batch([
            open.map(|_| Message::Done),
            iced::system::theme().map(Message::SystemTheme),
        ])
    }

    /// The main window is `id`, this large. No resize event tells the size a window opened at.
    pub(super) fn main_found(&mut self, id: window::Id, size: Size) -> Task<Message> {
        self.gui.call_area().set_main_window(id);
        self.update(Message::Panels(PanelMsg::Resized(size)))
    }

    /// Escape leaves full screen first; otherwise it closes the open card.
    pub(super) fn escape(&mut self, id: window::Id) -> Task<Message> {
        if self.is_covered() {
            return self.escape_covered();
        }
        // The other cards are the main window's.
        if let Some(which) = self.gui.own_window_of(id) {
            return self.escape_in_window(which);
        }
        self.gui
            .call_area()
            .escape(id)
            .or_else(|| self.leave_message())
            .unwrap_or_else(|| self.dismiss_card())
    }

    pub(super) fn fullscreen_key(&mut self, id: window::Id) -> Task<Message> {
        self.gui.call_area().fullscreen_key(id)
    }

    pub(super) fn input(&mut self, id: window::Id, at: Instant) -> Task<Message> {
        self.gui.call_area().input(id, at);
        Task::none()
    }

    pub(super) fn tick(&mut self, at: Instant) -> Task<Message> {
        self.gui.call_area().tick(at);
        Task::none()
    }

    /// Pointer and clock events wake the shell for every move, so they are listened to only
    /// while a window is full screen and has controls to hide.
    pub(super) fn calm_subscription(&self) -> Subscription<Message> {
        let windows = self.gui.call.windows();
        if !windows.any_fullscreen() {
            return Subscription::none();
        }
        let watch = iced::event::listen_with(input_event);
        if windows.waiting_for_calm() {
            Subscription::batch([
                watch,
                iced::time::every(CALM_CHECK).map(|_| Message::Tick(Instant::now())),
            ])
        } else {
            watch
        }
    }
}
