//! The message that tells someone their screen share is being watched, or no longer is.
//!
//! No Matrix spec says who watches a share, so this is an extension under our own namespace:
//! `com.alisonjenkins.photon.call.watching`, an Olm-encrypted to-device message for the one
//! device that shares. Other clients ignore it, and send none.

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// The event type of the message.
#[must_use]
pub fn event_type() -> String {
    extension_name("call.watching")
}

/// What the message says: whether this device watches the recipient's share in `room_id`.
#[must_use]
pub fn content(room_id: &str, watching: bool) -> Value {
    json!({ "room_id": room_id, "watching": watching })
}

/// Whether `content` says that its sender watches; `None` when it is malformed.
#[must_use]
pub fn is_watching(content: &Value) -> Option<bool> {
    content.get("watching")?.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_says_which_call_and_whether_the_sender_watches() {
        assert_eq!(event_type(), "com.alisonjenkins.photon.call.watching");
        let content = content("!call:example.org", true);
        assert_eq!(content.get("room_id"), Some(&json!("!call:example.org")));
        assert_eq!(is_watching(&content), Some(true));
    }

    #[test]
    fn a_malformed_message_says_nothing() {
        assert_eq!(is_watching(&json!({})), None);
        assert_eq!(is_watching(&json!({ "watching": "yes" })), None);
        assert_eq!(is_watching(&Value::Null), None);
    }
}
