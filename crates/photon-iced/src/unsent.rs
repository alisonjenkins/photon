//! The line under a message or file that could not be sent: why, with Retry and Delete.

use iced::widget::row;
use iced::widget::text;
use iced::{Alignment, Element, Widget as _};
use photon_api::timeline::Unsent;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::timeline::TimelineMsg;

/// The label of the button that sends the message again.
pub const RETRY: &str = "Retry";
/// The label of the button that drops the message. It was never sent, so nothing is asked first.
pub const DELETE: &str = "Delete";

/// What the line says about `unsent`.
#[must_use]
pub fn words(unsent: &Unsent) -> String {
    format!("Not sent. {}", unsent.reason.why())
}

/// The line under the message.
pub fn line<'a>(unsent: &Unsent) -> Element<'a, Message> {
    let button = |label, press| {
        focusable_button(text(label).size(look::size::SMALL), Message::Timeline(press))
            .padding([2, 8])
            .style(look::secondary)
    };
    row![
        text(words(unsent))
            .size(look::size::SMALL)
            .style(text::danger),
        button(RETRY, TimelineMsg::RetrySend(unsent.message.clone())),
        button(DELETE, TimelineMsg::DeleteUnsent(unsent.message.clone())),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .boxed()
}
