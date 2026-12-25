//! Read receipts and older history for the open room: while the window has focus, the core
//! marks the room's latest message read; a scroll near the top loads older
//! history; while the "New messages" line is scrolled out of view above, a pill jumps to it.

use std::time::Duration;

use iced::Event;
use iced::Subscription;
use iced::Task;
use iced::advanced::widget::Id;
use iced::advanced::widget::operate;
use iced::advanced::widget::operation::Animation;
use iced::widget::operation::scrollable;
use iced::widget::operation::scrollable::AbsoluteOffset;
use iced::event::Status;
use photon_api::PhotonCore;
use photon_api::timeline::MarkRead;

use super::Held;
use super::Message;
use super::Shell;
use super::now;
use crate::timeline::TimelineMsg;
use crate::timeline::marked_spot;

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

/// Scroll the "New messages" line into view near the top of the timeline that `scroll`
/// scrolls: the pill's jump.
pub(super) fn jump_to_line(scroll: Id) -> Task<Message> {
    operate(marked_spot(scroll.clone())).then(move |spot| {
        spot.map_or_else(Task::none, |spot| {
            let offset = AbsoluteOffset {
                x: None,
                y: Some(spot.jump),
            };
            scrollable::scroll_to(scroll.clone(), offset, Animation::Auto)
        })
    })
}

impl<C: PhotonCore> Shell<C> {
    /// Ask the core to mark the open room read, if the person can see it. The core decides
    /// whether anything is to send; a failed receipt waits, and [`Self::receipt_retry`] asks
    /// again once it is due.
    pub(super) fn mark_read(&mut self) -> Task<Message> {
        if !self.is_read() || !matches!(self.session, Held::SignedIn(_)) {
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

    /// Whether the person can read the window: it has the focus, and no lock over it.
    fn is_read(&self) -> bool {
        self.focused && !self.gui.app_lock.is_locked()
    }

    /// Tell the core whether the person can read the window.
    pub(super) fn tell_focus(&self) {
        self.core.focus_changed(self.is_read());
    }

    /// Tell the core whether the person can see the app, and mark the room read on return.
    pub(super) fn window_focused(&mut self, focused: bool) -> Task<Message> {
        if self.focused == focused {
            return Task::none();
        }
        self.focused = focused;
        self.tell_focus();
        if !focused {
            // The talk key's release goes to another window now.
            self.core.push_to_talk(false);
        }
        self.mark_read()
    }

    /// Look where the "New messages" line is drawn, so the pill shows while it is out of view
    /// above. Nothing when the room has no line.
    pub(super) fn place_line(&mut self) -> Task<Message> {
        // A row to scroll to takes the mark the line is found by; it is looked for after that.
        let area = self.gui.timeline_area();
        if !area.has_line() || area.landing().is_some() {
            return Task::none();
        }
        operate(marked_spot(area.scroll_id())).map(|spot| {
            let above = spot.is_some_and(|spot| spot.above);
            Message::Timeline(TimelineMsg::LinePlaced(above))
        })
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
