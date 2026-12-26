//! Dragging rooms and spaces into place.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::room_menu::DropAt;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::drag::DragMsg;
use crate::drag::Dragged;

/// What the shell says when the homeserver did not take the new order.
pub const NOT_MOVED: &str = "The new order could not be saved.";

impl<C: PhotonCore> Shell<C> {
    pub(super) fn drag(&mut self, message: DragMsg) -> Task<Message> {
        match message {
            DragMsg::Begin(what) => self.gui.set_dragged(Some(what)),
            DragMsg::End => self.gui.set_dragged(None),
            DragMsg::Drop { what, onto, at } => {
                self.gui.set_dragged(None);
                return self.drop_on(&what, &onto, at);
            }
            DragMsg::Moved(result) => {
                if result.is_err() {
                    self.notice = Some(tr(NOT_MOVED));
                }
                self.drain();
                self.refresh();
            }
        }
        Task::none()
    }

    fn drop_on(&mut self, what: &Dragged, onto: &Dragged, at: DropAt) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("a drop ignored: nobody is signed in");
            return Task::none();
        };
        let moving = match (what, onto) {
            (Dragged::Room(room), Dragged::Room(onto)) => {
                self.core.drop_room(session, room, onto, at)
            }
            (Dragged::Rail(part), Dragged::Rail(onto)) => {
                self.core.drop_on_rail(session, part, onto, at)
            }
            (Dragged::Room(_), Dragged::Rail(_)) | (Dragged::Rail(_), Dragged::Room(_)) => None,
        };
        self.notice = None;
        // A space may be in another folder already.
        self.refresh();
        moving.map_or_else(Task::none, |moving| {
            Task::perform(moving, |result| Message::Drag(DragMsg::Moved(result)))
        })
    }
}
