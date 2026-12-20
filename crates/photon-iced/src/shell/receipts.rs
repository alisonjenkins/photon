//! Read receipts and older history for the open room: while the window has focus, the core
//! marks the room's latest message read; a scroll to the top, or its button, loads older
//! history.

use std::time::Duration;

use iced::Event;
use iced::Subscription;
use iced::Task;
use iced::event::Status;
use photon_api::PhotonCore;
use photon_api::timeline::MarkRead;

use super::Held;
use super::Message;
use super::Shell;
use super::now;

/// How often to look whether a failed receipt is due again, while one waits.
const RETRY_CHECK: Duration = Duration::from_secs(1);

/// The window gaining or losing keyboard focus, as a message.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape `listen_with` takes"
)]
pub(super) fn window_focus(
    event: Event,
    _status: Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused(true)),
        Event::Window(iced::window::Event::Unfocused) => Some(Message::WindowFocused(false)),
        _ => None,
    }
}

impl<C: PhotonCore> Shell<C> {
    /// Ask the core to mark the open room read, if the person can see it. The core decides
    /// whether anything is to send; a failed receipt waits, and [`Self::receipt_retry`] asks
    /// again once it is due.
    pub(super) fn mark_read(&mut self) -> Task<Message> {
        if !self.focused || !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        match self.core.mark_read(now()) {
            MarkRead::Nothing => {
                self.receipt_due = None;
                Task::none()
            }
            MarkRead::Wait(due) => {
                self.receipt_due = Some(due);
                Task::none()
            }
            MarkRead::Send(sending) => {
                self.receipt_due = None;
                tracing::debug!("marking the open room read");
                Task::future(sending).discard()
            }
        }
    }

    /// Tell the core whether the person can see the app, and mark the room read on return.
    pub(super) fn window_focused(&mut self, focused: bool) -> Task<Message> {
        if self.focused == focused {
            return Task::none();
        }
        self.focused = focused;
        self.core.focus_changed(focused);
        self.mark_read()
    }

    /// A tick while a failed receipt waits to go again; nothing otherwise.
    pub(super) fn receipt_retry(&self) -> Subscription<Message> {
        if self.receipt_due.is_some() && self.focused {
            iced::time::every(RETRY_CHECK).map(|_| Message::ReceiptDue)
        } else {
            Subscription::none()
        }
    }

    /// Load the open room's older history; how it goes shows in the timeline view-model.
    pub(super) fn load_older(&self) -> Task<Message> {
        self.core.load_older().map_or_else(Task::none, |loading| {
            tracing::info!("loading older messages");
            Task::future(loading).discard()
        })
    }
}

#[cfg(test)]
mod tests {
    use iced::window;

    use super::*;

    fn focus_of(event: window::Event) -> Option<Message> {
        window_focus(Event::Window(event), Status::Ignored, window::Id::unique())
    }

    #[test]
    fn gaining_and_losing_focus_are_told_and_other_window_events_are_not() {
        assert!(matches!(
            focus_of(window::Event::Focused),
            Some(Message::WindowFocused(true))
        ));
        assert!(matches!(
            focus_of(window::Event::Unfocused),
            Some(Message::WindowFocused(false))
        ));
        assert!(focus_of(window::Event::Closed).is_none());
    }
}
