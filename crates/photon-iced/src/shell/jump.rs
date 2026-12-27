//! Going to one message and back: from a reply's quote, a link to a message or a search hit,
//! and scrolling its row into view.

use iced::Task;
use iced::advanced::widget::operate;
use iced::advanced::widget::operation::Animation;
use iced::widget::operation::scrollable;
use iced::widget::operation::scrollable::AbsoluteOffset;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::jump::JumpFailed;
use photon_api::session::BoxFuture;
use photon_api::timeline::NotificationKind;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::alerts::Clicked;
use crate::alerts::Pressed;
use crate::jump::JumpMsg;
use crate::timeline::marked_spot;

/// What the shell says when the message to go to is not there.
pub const MESSAGE_NOT_FOUND: &str = "That message could not be loaded.";

impl<C: PhotonCore> Shell<C> {
    pub(super) fn jump(&mut self, message: JumpMsg) -> Task<Message> {
        match message {
            JumpMsg::Answered { room, sent } => {
                if !sent {
                    self.alerts.notify_not_sent(&room);
                }
                self.refresh();
                Task::none()
            }
            JumpMsg::BackToReply => self.back_to_reply(),
            JumpMsg::Landed => {
                self.gui.timeline_area().landed();
                self.place_line()
            }
            JumpMsg::LoadNewer => self.load_newer(),
            JumpMsg::ShowLatest => self.show_latest(),
            JumpMsg::ShowAnswered { reply, answered } => self.show_answered(&reply, &answered),
            JumpMsg::ShowMessage(event) => {
                let Some(room) = self.gui.open_room_id().cloned() else {
                    return Task::none();
                };
                self.show_message(room, &event)
            }
            JumpMsg::Shown(result) => self.message_shown(result),
        }
    }

    /// Show `event` of `room`, opening the room first when another is open.
    pub(super) fn show_message(&mut self, room: RoomId, event: &EventId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!(%room, "message ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(%room, %event, "going to a message");
        let shown = self.core.show_message(session, room.clone(), event);
        self.going(room, shown)
    }

    /// Show what `reply` of the open room answers.
    fn show_answered(&mut self, reply: &EventId, answered: &EventId) -> Task<Message> {
        let (Held::SignedIn(session), Some(room)) = (&self.session, self.gui.open_room_id())
        else {
            return Task::none();
        };
        let room = room.clone();
        tracing::info!(%room, %reply, %answered, "going to what a reply answers");
        let shown = self
            .core
            .show_answered(session, room.clone(), reply, answered);
        self.going(room, shown)
    }

    fn back_to_reply(&mut self) -> Task<Message> {
        let (Held::SignedIn(session), Some(room)) = (&self.session, self.gui.open_room_id())
        else {
            return Task::none();
        };
        let room = room.clone();
        let Some(shown) = self.core.back_to_reply(session) else {
            return Task::none();
        };
        tracing::info!(%room, "going back to a reply");
        self.going(room, shown)
    }

    /// Follow the core to a message of `room`, which `shown` brings on screen.
    fn going(
        &mut self,
        room: RoomId,
        shown: BoxFuture<Result<(), JumpFailed>>,
    ) -> Task<Message> {
        self.notice = None;
        // A forum shows its posts, not its messages.
        self.gui.forum.show_as_chat(Some(room.clone()));
        let other_room = self.gui.open_room_id() != Some(&room);
        if other_room {
            self.leave_place();
        }
        let shown = Task::perform(shown, |result| Message::Jump(JumpMsg::Shown(result)));
        let follow = if other_room {
            self.core.forget_invite_failure();
            self.gui.emoji.close();
            self.gui.show_open_room(room);
            Task::batch([self.follow_side(), self.follow_pins(), self.follow_forum()])
        } else {
            Task::none()
        };
        self.refresh();
        Task::batch([shown, follow, self.land()])
    }

    /// Do what the user pressed on a notice.
    pub(super) fn notice_pressed(&mut self, clicked: &Clicked) -> Task<Message> {
        match &clicked.pressed {
            Pressed::Open => self.open_notified(clicked),
            Pressed::MarkRead => self
                .ask_room_menu(|core, session| core.mark_notified_read(session, &clicked.room)),
            Pressed::Reply(text) => self.reply_to_notice(clicked, text),
        }
    }

    fn reply_to_notice(&self, clicked: &Clicked, text: &str) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("an answer to a notice ignored: nobody is signed in");
            return Task::none();
        };
        let room = clicked.room.clone();
        let sending = self
            .core
            .reply_to_notice(session, &room, clicked.kind, text.to_owned());
        Task::perform(sending, move |sent| {
            Message::Jump(JumpMsg::Answered { room, sent })
        })
    }

    /// Open the room of a clicked notice, then go to the message it was about. The room opens
    /// first, so that a message among its newest shows there with the room still live.
    fn open_notified(&mut self, clicked: &Clicked) -> Task<Message> {
        let room = clicked.room.clone();
        // The user is not in it any more; the notice over the room list says why.
        if clicked.kind == NotificationKind::Removed {
            return Task::none();
        }
        let event = self.core.notified_message(&room, clicked.kind);
        if self.gui.open_room_id() == Some(&room)
            && let Some(event) = &event
        {
            self.going_to = None;
            return self.show_message(room, event);
        }
        if let Some(raised) = self.raise_room(&room) {
            return raised;
        }
        let opening = self.open_room(room.clone());
        self.going_to = event.map(|event| (room, event));
        opening
    }

    /// Go to the message `room` was opened for, if there is one.
    pub(super) fn go_on(&mut self, room: &RoomId) -> Task<Message> {
        match self.going_to.take_if(|(going, _)| going == room) {
            Some((room, event)) => self.show_message(room, &event),
            None if self.thread_to_open.is_some() => self.go_on_to_thread(room),
            None => self.back_to_place(room),
        }
    }

    /// The open room is about to go: remember where in it the user is.
    pub(super) fn leave_place(&mut self) {
        let left = self.gui.timeline_area().left_at();
        if let Some(room) = self.gui.open_room_id() {
            self.core.leave_at(room, left.as_ref());
        }
    }

    /// Go to where the user left `room`, which has opened at its newest messages.
    fn back_to_place(&mut self, room: &RoomId) -> Task<Message> {
        let (Held::SignedIn(session), Some(open)) = (&self.session, self.gui.open_room_id())
        else {
            return Task::none();
        };
        if open != room {
            return Task::none();
        }
        let Some(shown) = self.core.back_to_place(session, room) else {
            return Task::none();
        };
        tracing::info!(%room, "going back to where the room was left");
        // Where they were may be gone; the newest messages show then, which says enough.
        let shown = Task::perform(shown, |_| Message::Jump(JumpMsg::Shown(Ok(()))));
        self.refresh();
        Task::batch([shown, self.land()])
    }

    fn message_shown(&mut self, result: Result<(), JumpFailed>) -> Task<Message> {
        if result == Err(JumpFailed::NotFound) {
            self.notice = Some(tr(MESSAGE_NOT_FOUND));
        }
        self.drain();
        self.refresh();
        Task::batch([self.load_pictures(), self.land()])
    }

    /// Load the messages after the newest one shown, and keep that one in view.
    fn load_newer(&mut self) -> Task<Message> {
        let Some(loading) = self.core.load_newer() else {
            return Task::none();
        };
        tracing::info!("loading newer messages");
        self.gui.timeline_area().keep_newest();
        self.refresh();
        Task::future(loading).discard()
    }

    /// Go back to the room's newest messages, and scroll down to them.
    pub(super) fn show_latest(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        // `None` while the newest messages are loaded, though the view may be scrolled up.
        let going = self.core.show_latest(session);
        tracing::info!(loading = going.is_some(), "going back to the newest messages");
        let area = self.gui.timeline_area();
        area.going_to_newest();
        let scroll = area.scroll_id();
        self.refresh();
        // The timeline is anchored at its foot, so this holds when the newest rows come in.
        let foot = AbsoluteOffset {
            x: None,
            y: Some(0.0),
        };
        Task::batch([
            going.map_or_else(Task::none, |going| Task::future(going).discard()),
            scrollable::scroll_to(scroll, foot, Animation::Instant),
        ])
    }

    /// Scroll to the row a jump or a page of newer messages asked for, once it is drawn.
    pub(super) fn land(&mut self) -> Task<Message> {
        let Some(land) = self.gui.timeline_area().landing() else {
            return Task::none();
        };
        operate(marked_spot(land.scroll.clone())).then(move |spot| {
            spot.map_or_else(Task::none, |spot| {
                let offset = AbsoluteOffset {
                    x: None,
                    y: Some(land.offset(&spot)),
                };
                scrollable::scroll_to(land.scroll.clone(), offset, Animation::Instant)
                    .chain(Task::done(Message::Jump(JumpMsg::Landed)))
            })
        })
    }
}
