//! The line that says who is typing. It has its own place under the messages, held also while
//! nobody types, so that it comes and goes without moving what is being read. While a message
//! is picked from the keyboard, the line names the keys that act on it instead.

use iced::widget::{container, text};
use iced::Element;
use iced::Widget as _;
use photon_api::message_keys::message_keys_line;
use photon_api::timeline::TimelineRow;
use photon_api::timeline::typing_line;

use crate::look;
use crate::shell::Message;

/// Room for one line of small words, in pixels.
const HEIGHT: f32 = 18.0;

/// The line for the people of `names`, or for the `picked` message. It is always as tall.
pub fn typing_view<N: AsRef<str>>(
    names: &[N],
    picked: Option<&TimelineRow>,
) -> Element<'static, Message> {
    let line = picked
        .map(message_keys_line)
        .or_else(|| typing_line(names))
        .unwrap_or_default();
    let words = text(line)
        .size(look::size::SMALL)
        .width(iced::Length::Fill)
        .wrapping(text::Wrapping::None)
        .ellipsis(text::Ellipsis::End);
    container(words)
        .width(iced::Length::Fill)
        .height(HEIGHT)
        .clip(true)
        .boxed()
}
