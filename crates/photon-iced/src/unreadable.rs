//! The button under a message that will not decrypt, which may open it.

use iced::Element;
use iced::Widget as _;
use iced::widget::text;
use photon_api::EventId;
use photon_api::unreadable::KeyAnswer;
use photon_api::unreadable::Unlock;
use photon_text::tr;

use crate::encryption::EncryptionMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The label of the button that asks again for the key.
pub const ASK: &str = "Try again";
/// The label of the button that opens the encryption panel.
pub const OPEN: &str = "Unlock…";

/// What the shell reacts to about a message that will not decrypt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnreadableMsg {
    /// Ask again for this message's key.
    Ask(EventId),
    /// The asking ended.
    Answered(KeyAnswer),
}

/// The button for `event`.
pub fn button<'a>(unlock: Unlock, event: &EventId) -> Element<'a, Message> {
    let (label, press) = match unlock {
        Unlock::AskForKey => (tr(ASK), Message::Unreadable(UnreadableMsg::Ask(event.clone()))),
        Unlock::OpenEncryption => (tr(OPEN), Message::Encryption(EncryptionMsg::Toggle)),
    };
    focusable_button(text(label).size(look::size::SMALL), press)
        .padding([2, 8])
        .style(look::secondary)
        .boxed()
}
