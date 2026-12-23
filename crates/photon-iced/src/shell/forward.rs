//! Forwarding a message to other rooms.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::forward::ForwardMsg;
use crate::forward::SEARCH_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn forward(&mut self, message: ForwardMsg) -> Task<Message> {
        match message {
            ForwardMsg::Open(event) => {
                self.gui.timeline_area().close_actions();
                self.gui.forward.set_query(String::new());
                let opened = self.core.open_forward(&event);
                self.refresh();
                if !opened {
                    return Task::none();
                }
                let focus = iced::widget::operation::focus(SEARCH_FIELD);
                Task::batch([self.load_pictures(), focus])
            }
            ForwardMsg::Query(query) => {
                self.core.find_forward_rooms(&query);
                self.gui.forward.set_query(query);
                self.refresh();
                self.load_pictures()
            }
            ForwardMsg::Send(room) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let sending = self.core.forward_to(session, &room);
                self.refresh();
                sending.map_or_else(Task::none, |sending| {
                    tracing::info!(%room, "forwarding a message");
                    Task::perform(sending, |()| Message::Forward(ForwardMsg::Ended))
                })
            }
            ForwardMsg::Ended => {
                self.drain();
                self.refresh();
                Task::none()
            }
            ForwardMsg::Close => {
                self.core.close_forward();
                self.refresh();
                Task::none()
            }
        }
    }
}
