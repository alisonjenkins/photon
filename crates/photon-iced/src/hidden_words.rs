//! The button under a message that is hidden for a word in it, which shows it.

use iced::Element;
use iced::Widget as _;
use iced::widget::text;
use photon_api::EventId;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The button's label.
pub const SHOW: &str = "Show";

/// The button for the message `event`.
pub fn button<'a>(event: &EventId) -> Element<'a, Message> {
    focusable_button(
        text(tr(SHOW)).size(look::size::SMALL),
        Message::Uncover(event.clone()),
    )
    .padding([2, 8])
    .style(look::secondary)
    .boxed()
}
