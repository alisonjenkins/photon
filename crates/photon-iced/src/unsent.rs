//! The line under a message or file that is on its way, with Cancel, or that could not be sent:
//! why, with Retry and Delete.

use iced::widget::row;
use iced::widget::text;
use iced::{Alignment, Element, Widget as _};
use photon_api::UnsentId;
use photon_api::timeline::Unsent;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::timeline::TimelineMsg;

/// The label of the button that calls off a message on its way.
pub const CANCEL: &str = "Cancel";
/// The label of the button that sends the message again.
pub const RETRY: &str = "Retry";
/// The label of the button that drops the message. It was never sent, so nothing is asked first.
pub const DELETE: &str = "Delete";

/// What the line says about `unsent`.
#[must_use]
pub fn words(unsent: &Unsent) -> String {
    tr!("Not sent. {why}", why = unsent.reason.why())
}

/// `line`, which says a message is on its way, with Cancel after it.
///
/// Cancel is as tall as the words, so a message does not move when it has gone.
pub fn on_its_way<'a>(line: Element<'a, Message>, message: &UnsentId) -> Element<'a, Message> {
    let cancel = focusable_button(
        text(tr(CANCEL)).size(look::size::SMALL),
        Message::Timeline(TimelineMsg::CancelSend(message.clone())),
    )
    .padding([0, 4])
    .style(look::ghost);
    row![line, cancel]
        .spacing(4)
        .align_y(Alignment::Center)
        .boxed()
}

/// The line under a message that was not sent.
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
        button(tr(RETRY), TimelineMsg::RetrySend(unsent.message.clone())),
        button(tr(DELETE), TimelineMsg::DeleteUnsent(unsent.message.clone())),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .boxed()
}
