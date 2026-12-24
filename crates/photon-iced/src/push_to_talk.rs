//! The push-to-talk key: its presses and releases as messages for the shell.
//!
//! It is heard whatever has focus, a text field included, so the key can be held while typing;
//! only a key that types something ([`TalkKey::types`]) is left to the field. Photon hears it
//! only while one of its windows is in front.

use iced::Event;
use iced::event::Status;
use iced::keyboard;
use iced::keyboard::key::Code;
use iced::keyboard::key::Physical;
use photon_api::voice::TalkKey;

use crate::shell::Message;

/// A key that can be the push-to-talk key went down or up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalkKeyMsg {
    pub key: TalkKey,
    pub held: bool,
}

/// The talk key `code` is, read by its place on the keyboard, so it is one key on every layout.
pub(crate) const fn talk_key(code: Code) -> Option<TalkKey> {
    Some(match code {
        Code::ControlRight => TalkKey::RightCtrl,
        Code::AltRight => TalkKey::RightAlt,
        Code::ShiftRight => TalkKey::RightShift,
        Code::Pause => TalkKey::Pause,
        Code::F8 => TalkKey::F8,
        Code::F9 => TalkKey::F9,
        Code::F10 => TalkKey::F10,
        Code::Backquote => TalkKey::Backquote,
        _ => return None,
    })
}

/// The message a keyboard event is, if it is a talk key going down or up. A held key that
/// repeats is still held, so it says nothing.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape `listen_with` takes"
)]
pub fn key(event: Event, status: Status, _: iced::window::Id) -> Option<Message> {
    let (physical, held) = match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            physical_key,
            repeat: false,
            ..
        }) => (physical_key, true),
        Event::Keyboard(keyboard::Event::KeyReleased { physical_key, .. }) => (physical_key, false),
        _ => return None,
    };
    let Physical::Code(code) = physical else {
        return None;
    };
    let key = talk_key(code)?;
    if held && key.types() && status == Status::Captured {
        return None;
    }
    Some(Message::TalkKey(TalkKeyMsg { key, held }))
}
