//! The shell on a phone: the page kept clear of the system's bars, and the back key.

use iced::widget::container;
use iced::window;
use iced::{Element, Fill, Subscription, Task, Widget as _};
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::panels::{PanelMsg, Rooms};
use crate::phone::Phone;
use crate::watch::WatchMsg;

/// The back key or gesture, whatever widget has the keys: it is never text.
// `listen_with` hands the event by value.
#[allow(clippy::needless_pass_by_value)]
fn back_key(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    matches!(
        event,
        iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Named(Named::BrowserBack),
            ..
        })
    )
    .then_some(Message::Escape(id))
}

impl<C: PhotonCore> Shell<C> {
    /// Run on `phone`.
    #[must_use]
    pub fn with_phone(mut self, phone: Phone) -> Self {
        self.phone = Some(phone);
        self
    }

    /// `page` beside the system's bars, and not under them.
    pub(super) fn clear_of_bars<'a>(&self, page: Element<'a, Message>) -> Element<'a, Message> {
        let Some(phone) = &self.phone else {
            return page;
        };
        let room = phone.bars().padding(self.gui.panels().size());
        container(page)
            .width(Fill)
            .height(Fill)
            .padding(room)
            .boxed()
    }

    /// The back key, which only a phone has.
    pub(super) fn back_subscription(&self) -> Subscription<Message> {
        if self.phone.is_some() {
            iced::event::listen_with(back_key)
        } else {
            Subscription::none()
        }
    }

    /// Go back with nothing left to close: from a call's chat to the call, from a room to the
    /// list of rooms, and from there out of the app. Does nothing off a phone.
    pub(super) fn back_out(&mut self) -> Task<Message> {
        let Some(phone) = &self.phone else {
            return Task::none();
        };
        let signed_in = matches!(self.session, Held::SignedIn(_));
        let rooms = self.gui.panels().place(self.gui.call.held()).rooms;
        let in_a_room = self.gui.panels().is_phone() && rooms == Rooms::Away;
        if signed_in && in_a_room && !self.is_covered() {
            if self.gui.call.held() && !self.gui.watch.chat_folded() {
                self.gui.watch.update(WatchMsg::ToggleChat);
            } else {
                self.gui.panels_update(PanelMsg::ToggleRooms);
            }
        } else {
            phone.leave();
        }
        Task::none()
    }

    /// The list of rooms is the whole page here, so going back from it leaves the app rather
    /// than returning to the room.
    pub(super) fn list_is_the_page(&self) -> bool {
        self.phone.is_some() && self.gui.panels().is_phone()
    }
}
