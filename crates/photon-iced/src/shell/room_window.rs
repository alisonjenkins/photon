//! What the window of a whole room does that a thread's does not: reading it, its older history,
//! and what opens in the main window.

use iced::Subscription;
use iced::Task;
use iced::widget::operation;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::timeline::MarkRead;

use super::Held;
use super::Message;
use super::Shell;
use super::now;
use super::receipts;
use super::thread_window::point_out;
use crate::send_files::At;
use crate::thread_window::OwnWindow;
use crate::timeline::TimelineRequest;

impl<C: PhotonCore> Shell<C> {
    /// Do what a message in the room's window asks for.
    pub(super) fn room_window_request(&mut self, request: TimelineRequest) -> Task<Message> {
        match request {
            TimelineRequest::LoadOlder => {
                self.core.load_older_in_kept_room().map_or_else(Task::none, |loading| {
                    tracing::info!("loading older messages in the room's window");
                    Task::future(loading).discard()
                })
            }
            TimelineRequest::OpenThread { root } => self.open_thread_in_main(root),
            TimelineRequest::Reply { event, .. } => {
                let at = At::Window(OwnWindow::Room);
                let Some(draft) = self.composer_at(at).draft().cloned() else {
                    return Task::none();
                };
                tracing::info!("replying to a message in the room's window");
                self.core.reply_to(&draft, &event);
                self.show_reply_of(&draft);
                self.drafts_changed = true;
                operation::focus(OwnWindow::Room.field_id())
            }
            request => self.timeline_request(request),
        }
    }

    /// The text in the window `which` changed: its lists follow, and a room hears of the typing.
    pub(super) fn after_writing(&mut self, which: OwnWindow) -> Task<Message> {
        let suggested = self.suggest_in_window(which);
        let draft = self.gui.own_window_ref(which).composer.draft().cloned();
        let typing = draft
            .filter(|_| which == OwnWindow::Room && matches!(self.session, Held::SignedIn(_)))
            .map_or_else(Task::none, |draft| self.notice_typing(&draft));
        Task::batch([suggested, typing])
    }

    /// Show the message a reply quotes, which may be far above it, in the main window.
    pub(super) fn go_to_in_main(&mut self, which: OwnWindow, event: &EventId) -> Task<Message> {
        let Some(room) = self.gui.own_window_ref(which).timeline.room().cloned() else {
            return Task::none();
        };
        let shown = self.show_message(room, event);
        Task::batch([shown, self.show_main()])
    }

    /// Open the thread at `thread` of the window's room in the main window, which shows threads.
    fn open_thread_in_main(&mut self, thread: EventId) -> Task<Message> {
        if let Some(raised) = self.raise_thread(&thread) {
            return raised;
        }
        let Some(room) = self.core.kept_room().snapshot().room.clone() else {
            return Task::none();
        };
        let opened = if self.gui.open_room_id() == Some(&room) {
            self.timeline_request(TimelineRequest::OpenThread { root: thread })
        } else {
            let opening = self.open_room(room.clone());
            self.thread_to_open = Some((room, thread));
            opening
        };
        Task::batch([opened, self.show_main()])
    }

    /// Open the thread that `room` was opened for, if there is one.
    pub(super) fn go_on_to_thread(&mut self, room: &RoomId) -> Task<Message> {
        match self.thread_to_open.take_if(|(going, _)| going == room) {
            Some((_, thread)) => self.timeline_request(TimelineRequest::OpenThread { root: thread }),
            None => Task::none(),
        }
    }

    /// Bring the room's window up, when it shows `room`: `None` when it does not.
    pub(super) fn raise_room(&self, room: &RoomId) -> Option<Task<Message>> {
        let id = self.gui.room_window.id()?;
        let kept = self.core.kept_room().snapshot();
        (kept.room.as_ref() == Some(room)).then(|| point_out(id))
    }

    /// The person can read the room's window: it has the focus, and no lock over it.
    fn reads_room_window(&self) -> bool {
        self.gui.room_window.focused && !self.gui.app_lock.is_locked()
    }

    /// Tell the core whether the person can read the room's window.
    pub(super) fn tell_room_window_focus(&self) {
        self.core.kept_room_focused(self.reads_room_window());
    }

    /// The room's window has the keyboard, or lost it.
    pub(super) fn room_window_focused(&mut self, focused: bool) -> Task<Message> {
        if self.gui.room_window.focused == focused {
            return Task::none();
        }
        self.gui.room_window.focused = focused;
        self.tell_room_window_focus();
        self.mark_kept_room_read()
    }

    /// As [`Self::mark_read`], for the room in the window of its own.
    pub(super) fn mark_kept_room_read(&mut self) -> Task<Message> {
        if !self.reads_room_window() || !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        self.kept_receipt_due = None;
        match self.core.mark_kept_room_read(now()) {
            MarkRead::Nothing => Task::none(),
            MarkRead::Wait(due) => {
                self.kept_receipt_due = Some(due);
                Task::none()
            }
            MarkRead::Send(sending) => {
                tracing::debug!("marking the room in its own window read");
                Task::future(sending).discard()
            }
        }
    }

    /// The thread's window has the keyboard, or lost it.
    pub(super) fn thread_window_focused(&mut self, focused: bool) -> Task<Message> {
        self.gui.thread_window.focused = focused;
        self.mark_threads_read()
    }

    /// Mark the open thread read, and the one in the window of its own, each while the person
    /// can read it. The core decides whether anything is to send.
    pub(super) fn mark_threads_read(&self) -> Task<Message> {
        if self.gui.app_lock.is_locked() || !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        let open = self.focused.then(|| self.core.mark_thread_read());
        let kept = self
            .gui
            .thread_window
            .focused
            .then(|| self.core.mark_kept_thread_read());
        let marking = [open, kept].into_iter().flatten().flatten();
        Task::batch(marking.map(|marking| Task::future(marking).discard()))
    }

    /// The focus coming to Photon or leaving it. The windows of their own do not count as the
    /// main one, whose open room the focus marks as read; each marks what it shows.
    pub(super) fn focus_changes(&self) -> Subscription<Message> {
        iced::event::listen_with(receipts::window_focus)
            .with((self.gui.thread_window.id(), self.gui.room_window.id()))
            .filter_map(|((thread, room), (window, focused))| {
                if thread == Some(window) {
                    Some(Message::ThreadWindowFocused(focused))
                } else if room == Some(window) {
                    Some(Message::RoomWindowFocused(focused))
                } else {
                    Some(Message::WindowFocused(focused))
                }
            })
    }
}
