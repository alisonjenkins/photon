//! Typing or pasting while no text field has the focus, which goes to the composer: the user
//! need not click it first.
//!
//! Only what no widget took gets here. A shortcut keeps its keys, and so does the talk key;
//! a space alone starts nothing, as it is what presses a button.

use iced::Event;
use iced::event::Status;
use iced::keyboard;
use iced::keyboard::Key;
use iced::keyboard::key::Code;
use iced::keyboard::key::Physical;
use iced::window;
use photon_text::tr;

use crate::shell::Message;

/// What was typed while no text field had the focus.
#[derive(Clone, PartialEq, Eq)]
pub enum TypedMsg {
    /// A key that writes `text`. `code` is the key itself, for the shell to match against
    /// the shortcuts and the talk key.
    Text {
        window: window::Id,
        code: Option<Code>,
        text: String,
    },
    /// Ctrl+V, or Command+V on a Mac.
    Paste(window::Id),
}

impl std::fmt::Debug for TypedMsg {
    // What the user is writing stays out of logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text { .. } => "Text",
            Self::Paste(_) => tr!("Paste"),
        })
    }
}

/// The message a key press no widget took is, when it writes something or pastes.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape `listen_with` takes"
)]
pub fn key(event: Event, status: Status, window: window::Id) -> Option<Message> {
    if status == Status::Captured {
        return None;
    }
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        text,
        ..
    }) = event
    else {
        return None;
    };
    if modifiers.command() {
        let pastes = !modifiers.shift()
            && !modifiers.alt()
            && matches!(key.as_ref(), Key::Character("v" | "V"));
        return pastes.then_some(Message::Typed(TypedMsg::Paste(window)));
    }
    if modifiers.control() || modifiers.logo() || modifiers.alt() {
        return None;
    }
    let text = text?;
    if text.chars().any(char::is_control) || text.trim().is_empty() {
        return None;
    }
    let code = match physical_key {
        Physical::Code(code) => Some(code),
        Physical::Unidentified(_) => None,
    };
    Some(Message::Typed(TypedMsg::Text {
        window,
        code,
        text: text.to_string(),
    }))
}
