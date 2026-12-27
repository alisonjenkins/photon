//! The cards layer: modal cards (dialogs, pickers, settings, viewer) drawn over a dim layer.
//!
//! A card is any view the shell puts in the layer; the layer dims the window, keeps clicks
//! from reaching what is under it, and closes the top card on Escape or a click outside it.
//! Which card is open stays with the area that owns it, so a lane that adds a card edits its
//! own area and one line in the shell's [`top_card`](crate::frontend::IcedFrontend::top_card).

use iced::Widget as _;
use iced::widget::{center, mouse_area, opaque, stack};
use iced::{Color, Element, Fill};

use crate::shell::Message;

/// What the cards layer reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardsMsg {
    /// Close the top card: Escape, or a click outside it.
    Dismiss,
}

/// Escape asks to dismiss the top card; any other key asks for nothing.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn escape_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    matches!(
        event,
        Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }
    )
    .then_some(Message::Cards(CardsMsg::Dismiss))
}

/// `base` with `card` over a dim layer, or `base` alone when no card is open. On a
/// `phone` the card has nearly all the window.
#[must_use]
pub fn layer<'a>(
    base: Element<'a, Message>,
    card: Option<Element<'a, Message>>,
    phone: bool,
) -> Element<'a, Message> {
    // The window keeps its place in the widget tree whether a card is open or not, so a card
    // does not lose where its lists were scrolled to.
    let Some(card) = card else {
        return stack![base].boxed();
    };
    let dim = mouse_area(
        iced::widget::container(iced::widget::Space::new())
            .width(Fill)
            .height(Fill)
            .style(|_| iced::widget::container::background(Color::from_rgba(0.0, 0.0, 0.0, 0.45))),
    )
    .on_press(Message::Cards(CardsMsg::Dismiss));
    let (around, within) = if phone { (8, 12) } else { (32, 16) };
    // Behind the card nothing takes focus, so Tab stays on the card.
    stack![
        crate::inert::inert(base),
        opaque(dim),
        center(opaque(
            iced::widget::container(card)
                .padding(within)
                .style(crate::look::raised)
        ))
        .padding(around)
    ]
    .boxed()
}
