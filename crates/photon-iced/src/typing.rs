//! The line that says who is typing. It has its own place under the messages, held also while
//! nobody types, so that it comes and goes without moving what is being read.

use iced::widget::{container, text};
use iced::Element;
use iced::Widget as _;
use photon_api::timeline::typing_line;

use crate::look;
use crate::shell::Message;

/// Room for one line of small words, in pixels.
const HEIGHT: f32 = 18.0;

/// The line for the people of `names`, always as tall, however many they are.
pub fn typing_view<N: AsRef<str>>(names: &[N]) -> Element<'static, Message> {
    let words = text(typing_line(names).unwrap_or_default())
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
