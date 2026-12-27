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
    window: iced::window::Id,
) -> Option<(iced::window::Id, bool)> {
    match event {
        Event::Window(iced::window::Event::Focused) => Some((window, true)),
        Event::Window(iced::window::Event::Unfocused) => Some((window, false)),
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

    /// Whether the person can read the open room: the window has the focus, no lock is over it,
    /// and the chat is drawn.
    fn is_read(&self) -> bool {
        self.focused && !self.gui.app_lock.is_locked() && self.gui.chat_on_screen()
    }

    /// Tell the core when the chat goes behind something or comes back, and mark the room read
    /// once it is back, beside what a message has `done`.
    pub(super) fn follow_reading(&mut self, done: Task<Message>) -> Task<Message> {
        if Some(self.is_read()) == self.told_read {
            return done;
        }
        self.tell_focus();
        Task::batch([done, self.mark_read()])
    }

    /// Tell the core whether the person can read the open room.
    pub(super) fn tell_focus(&mut self) {
        let read = self.is_read();
        self.told_read = Some(read);
        self.core.focus_changed(read);
        self.core.looks_at_people(self.focused);
        self.tell_room_window_focus();
    }

    /// Tell the core whether the person can see the app, and mark the room read on return.
    pub(super) fn window_focused(&mut self, focused: bool) -> Task<Message> {
        if self.focused == focused {
            return Task::none();
        }
        self.focused = focused;
        let messages = self.gui.timeline_area();
        messages.emoji_clock = messages.emoji_clock.awake(focused);
        self.tell_focus();
        if !focused {
            // The talk key's release goes to another window now.
            self.core.push_to_talk(false);
        }
        Task::batch([self.mark_read(), self.mark_threads_read()])
    }

    /// Look where the "New messages" line is drawn, so the pill shows while it is out of view
    /// above. Nothing when the room has no line.
    pub(super) fn place_line(&mut self) -> Task<Message> {
        // A row to scroll to takes the mark the line is found by; it is looked for after that.
        let area = self.gui.timeline_area();
        if !area.has_line() || area.landing().is_some() {
            return Task::none();
        }
        let finder = area.line.finder();
        operate(marked_spot(area.scroll_id())).then(move |spot| {
            let above = spot.is_some_and(|spot| spot.above);
            // Every message builds the window again, so there is none for a line that stayed.
            if finder.found(above) {
                Task::done(Message::Timeline(TimelineMsg::LinePlaced(above)))
            } else {
                Task::none()
            }
        })
    }

    /// A tick while a failed receipt waits to go again; nothing otherwise.
    pub(super) fn receipt_retry(&self) -> Subscription<Message> {
        let main = self.receipt_due.is_some() && self.focused;
        let kept = self.kept_receipt_due.is_some() && self.gui.room_window.focused;
        if main || kept {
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

    #[test]
    fn gaining_and_losing_focus_are_told_and_other_window_events_are_not() {
        let id = window::Id::unique();
        let focus_of = |event| window_focus(Event::Window(event), Status::Ignored, id);
        assert_eq!(focus_of(window::Event::Focused), Some((id, true)));
        assert_eq!(focus_of(window::Event::Unfocused), Some((id, false)));
        assert_eq!(focus_of(window::Event::Closed), None);
    }
}
