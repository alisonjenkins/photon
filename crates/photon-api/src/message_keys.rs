//! What single keys do to the message picked from the keyboard ([`Action::PickMessage`]).
//!
//! [`Action::PickMessage`]: crate::keymap::Action::PickMessage

use photon_text::tr;

use crate::keymap::Key;
use crate::timeline::TimelineRow;

/// What a key, pressed alone, does while a message is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKey {
    /// Pick the message before it.
    Older,
    /// Pick the message after it, or none after the newest.
    Newer,
    /// Answer it.
    Reply,
    /// Change what it says.
    Edit,
    /// Open its thread.
    Thread,
    /// Choose an emoji to react with.
    React,
    /// Tick it, to act on several messages at once.
    Select,
    /// Ask whether to delete it.
    Delete,
    /// Open the menu with everything else.
    More,
}

impl MessageKey {
    /// What `key` does, or `None` for a key that does nothing here.
    #[must_use]
    pub const fn of(key: Key) -> Option<Self> {
        Some(match key {
            Key::ArrowUp => Self::Older,
            Key::ArrowDown => Self::Newer,
            Key::R => Self::Reply,
            Key::E => Self::Edit,
            Key::T => Self::Thread,
            Key::A => Self::React,
            Key::S => Self::Select,
            Key::D => Self::Delete,
            Key::Enter => Self::More,
            _ => return None,
        })
    }

    /// Whether the user may do it to the message of `row`.
    #[must_use]
    pub const fn works_on(self, row: &TimelineRow) -> bool {
        match self {
            Self::Edit => row.edit.is_some(),
            Self::Delete => row.redact.is_some(),
            Self::Older
            | Self::Newer
            | Self::Reply
            | Self::Thread
            | Self::React
            | Self::Select
            | Self::More => true,
        }
    }
}

/// The line that names the keys for the message of `row`, leaving out what the user may not
/// do to it.
#[must_use]
pub fn message_keys_line(row: &TimelineRow) -> String {
    let keys = [
        (MessageKey::Older, tr!("↑↓ move")),
        (MessageKey::Reply, tr!("R reply")),
        (MessageKey::Edit, tr!("E edit")),
        (MessageKey::Thread, tr!("T thread")),
        (MessageKey::React, tr!("A react")),
        (MessageKey::Select, tr!("S select")),
        (MessageKey::Delete, tr!("D delete")),
        (MessageKey::More, tr!("Enter more")),
    ];
    let mut words: Vec<&str> = keys
        .into_iter()
        .filter(|(key, _)| key.works_on(row))
        .map(|(_, words)| words)
        .collect();
    words.push(tr!("Esc back"));
    words.join("  ·  ")
}
