//! A word from one device in a call to another about itself: that it watches the other's
//! screen share, that its person is deafened, or that they ask the other to mute or to leave.
//!
//! No Matrix spec has these, so these are extensions under our own namespace, such as
//! `com.alisonjenkins.photon.call.watching`: Olm-encrypted to-device messages. Other clients
//! ignore them, and send none.

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// What a device says of itself, as true or no longer true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerWord {
    /// It watches the screen share of the device it tells.
    Watching,
    /// It plays nobody.
    Deafened,
    /// Its person asks the one it tells to mute their microphone.
    AsksToMute,
    /// Its person, a moderator of the room, takes the one it tells out of the call.
    TakesOut,
    /// It has just joined, and asks the one it tells for the key of what they send.
    AsksForKey,
}

impl PeerWord {
    /// Every word.
    pub const ALL: [Self; 5] = [
        Self::Watching,
        Self::Deafened,
        Self::AsksToMute,
        Self::TakesOut,
        Self::AsksForKey,
    ];

    /// The word that goes as `event_type`, if one does.
    #[must_use]
    pub fn of(event_type: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|word| word.event_type() == event_type)
    }

    const fn field(self) -> &'static str {
        match self {
            Self::Watching => "watching",
            Self::Deafened => "deafened",
            Self::AsksToMute => "asks_to_mute",
            Self::TakesOut => "takes_out",
            Self::AsksForKey => "asks_for_key",
        }
    }

    /// The event type of the message.
    #[must_use]
    pub fn event_type(self) -> String {
        extension_name(match self {
            Self::Watching => "call.watching",
            Self::Deafened => "call.deafened",
            Self::AsksToMute => "call.ask_to_mute",
            Self::TakesOut => "call.take_out",
            Self::AsksForKey => "call.ask_for_key",
        })
    }

    /// What the message says: whether the word holds for this device in the call in `room_id`.
    #[must_use]
    pub fn content(self, room_id: &str, holds: bool) -> Value {
        json!({ "room_id": room_id, self.field(): holds })
    }

    /// Whether `content` says that the word holds for its sender; `None` when it is malformed.
    #[must_use]
    pub fn holds(self, content: &Value) -> Option<bool> {
        content.get(self.field())?.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_word_has_a_type_of_its_own_and_is_known_by_it() {
        let types = PeerWord::ALL.map(PeerWord::event_type);
        assert_eq!(
            types,
            [
                "com.alisonjenkins.photon.call.watching",
                "com.alisonjenkins.photon.call.deafened",
                "com.alisonjenkins.photon.call.ask_to_mute",
                "com.alisonjenkins.photon.call.take_out",
                "com.alisonjenkins.photon.call.ask_for_key"
            ]
        );
        for word in PeerWord::ALL {
            assert_eq!(PeerWord::of(&word.event_type()), Some(word));
        }
        assert_eq!(PeerWord::of("m.room.message"), None);
    }

    #[test]
    fn the_message_says_which_call_and_whether_the_word_holds() {
        for word in PeerWord::ALL {
            let content = word.content("!call:example.org", true);
            assert_eq!(content.get("room_id"), Some(&json!("!call:example.org")));
            assert_eq!(word.holds(&content), Some(true));
        }
    }

    #[test]
    fn a_malformed_message_says_nothing() {
        let word = PeerWord::Watching;
        assert_eq!(word.holds(&json!({})), None);
        assert_eq!(word.holds(&json!({ "watching": "yes" })), None);
        assert_eq!(word.holds(&json!({ "deafened": true })), None);
        assert_eq!(word.holds(&Value::Null), None);
    }
}
