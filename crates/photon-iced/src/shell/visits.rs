//! Back and forward through the rooms opened since sign-in: by shortcut, or with the mouse's
//! back and forward buttons.

use iced::Event;
use iced::Task;
use iced::mouse;
use iced::window;
use photon_api::PhotonCore;
use photon_api::navigation::Visit;

use super::Held;
use super::Message;
use super::Shell;

/// The mouse's back or forward button going down, with the window it was pressed in.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape `listen_with` takes"
)]
pub fn mouse_button(event: Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    let visit = match event {
        Event::Mouse(mouse::Event::ButtonPressed(button)) => match button {
            mouse::Button::Back => Visit::Back,
            mouse::Button::Forward => Visit::Forward,
            _ => return None,
        },
        _ => return None,
    };
    Some(Message::VisitButton(visit, id))
}

impl<C: PhotonCore> Shell<C> {
    /// Open the room `visit` leads to, as a click on its row does.
    pub(super) fn visit_room(&mut self, visit: Visit) -> Task<Message> {
        self.core
            .visit_room(visit)
            .map_or_else(Task::none, |room| self.update(Message::OpenRoom(room)))
    }

    /// The mouse's back or forward button: the shortcut's move, and like the shortcut only
    /// while signed in with no card open. The rooms are in the main window only.
    pub(super) fn visit_button(&mut self, visit: Visit, window: window::Id) -> Task<Message> {
        let elsewhere = self
            .gui
            .call
            .windows()
            .main()
            .is_some_and(|main| main != window);
        if elsewhere || !matches!(self.session, Held::SignedIn(_)) || self.gui.has_card() {
            return Task::none();
        }
        self.visit_room(visit)
    }
}

#[cfg(test)]
mod tests {
    use iced::event::Status;

    use super::*;

    #[test]
    fn only_the_back_and_forward_buttons_move_between_rooms() {
        let id = window::Id::unique();
        let pressed = |button| {
            let event = Event::Mouse(mouse::Event::ButtonPressed(button));
            mouse_button(event, Status::Ignored, id)
        };
        assert_eq!(
            pressed(mouse::Button::Back),
            Some(Message::VisitButton(Visit::Back, id))
        );
        assert_eq!(
            pressed(mouse::Button::Forward),
            Some(Message::VisitButton(Visit::Forward, id))
        );
        assert_eq!(pressed(mouse::Button::Left), None);
    }
}
