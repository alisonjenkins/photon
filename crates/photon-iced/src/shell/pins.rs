//! Following what is pinned in the open room, pinning, and going to a pinned message.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::pins::PinsMsg;

/// What the shell says when a message was not pinned or unpinned.
pub const PINS_NOT_CHANGED: &str = "The pinned messages could not be changed.";

impl<C: PhotonCore> Shell<C> {
    pub(super) fn pins(&mut self, message: PinsMsg) -> Task<Message> {
        match message {
            PinsMsg::Followed(goes_on) => {
                self.refresh();
                if goes_on {
                    self.follow_pins()
                } else {
                    Task::none()
                }
            }
            PinsMsg::Hide => {
                self.gui.timeline_area().pins.hide();
                Task::none()
            }
            PinsMsg::Set { event, pinned } => self.set_pinned(&event, pinned),
            PinsMsg::Changed(taken) => {
                if !taken {
                    self.notice = Some(tr(PINS_NOT_CHANGED));
                }
                self.follow_pins()
            }
            PinsMsg::Show(event) => {
                let Some(room) = self.gui.open_room_id().cloned() else {
                    return Task::none();
                };
                self.gui.timeline_area().pins.next();
                self.show_message(room, &event)
            }
        }
    }

    /// Follow what is pinned in the open room, unless it is followed.
    pub(super) fn follow_pins(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(room) = self.gui.open_room_id() else {
            return Task::none();
        };
        self.core
            .follow_pins(session, room)
            .map_or_else(Task::none, |next| {
                Task::perform(next, |goes_on| Message::Pins(PinsMsg::Followed(goes_on)))
            })
    }

    fn set_pinned(&mut self, event: &EventId, pinned: bool) -> Task<Message> {
        self.gui.close_actions();
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("pin ignored: nobody is signed in");
            return Task::none();
        };
        let Some(changing) = self.core.set_pinned(session, event, pinned) else {
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, pinned, "changing the pinned messages");
        Task::perform(changing, |taken| Message::Pins(PinsMsg::Changed(taken)))
    }
}
