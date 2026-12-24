//! Which edits of a message count.

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk_base::check_validity_of_replacement_events;

/// Whether `edit` changes `message` by Matrix's rules: it is by the same sender, and encrypted
/// if the message was.
///
/// The timeline and the search index check this themselves. Code that reads edits on its own
/// asks here.
pub fn is_valid_edit(message: &TimelineEvent, edit: &TimelineEvent) -> bool {
    check_validity_of_replacement_events(
        message.raw(),
        message.encryption_info().map(|info| &**info),
        edit.raw(),
        edit.encryption_info().map(|info| &**info),
    )
    .inspect_err(|error| tracing::warn!(%error, "an edit that does not count was left out"))
    .is_ok()
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use std::sync::Arc;

    use matrix_sdk::deserialized_responses::{
        AlgorithmInfo, DecryptedRoomEvent, EncryptionInfo, VerificationState,
    };
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::user_id;
    use serde_json::{Value, json};

    use super::*;

    const ALICE: &str = "@alice:example.org";

    fn plain(json: &Value) -> TimelineEvent {
        TimelineEvent::from_plaintext(Raw::new(json).expect("an event").cast_unchecked())
    }

    fn encrypted(json: &Value) -> TimelineEvent {
        TimelineEvent::from_decrypted(
            DecryptedRoomEvent {
                event: Raw::new(json).expect("an event").cast_unchecked(),
                encryption_info: Arc::new(EncryptionInfo {
                    sender: user_id!("@alice:example.org").to_owned(),
                    sender_device: None,
                    forwarder: None,
                    algorithm_info: AlgorithmInfo::MegolmV1AesSha2 {
                        curve25519_key: String::new(),
                        sender_claimed_keys: std::collections::BTreeMap::new(),
                        session_id: None,
                    },
                    verification_state: VerificationState::Verified,
                }),
                unsigned_encryption_info: None,
            },
            None,
        )
    }

    fn message() -> Value {
        json!({
            "type": "m.room.message", "event_id": "$message", "sender": ALICE,
            "origin_server_ts": 1, "room_id": "!room:example.org",
            "content": { "msgtype": "m.text", "body": "Lunch at one" },
        })
    }

    fn edit(sender: &str) -> Value {
        json!({
            "type": "m.room.message", "event_id": "$edit", "sender": sender,
            "origin_server_ts": 2, "room_id": "!room:example.org",
            "content": {
                "msgtype": "m.text", "body": "* Lunch at two",
                "m.new_content": { "msgtype": "m.text", "body": "Lunch at two" },
                "m.relates_to": { "rel_type": "m.replace", "event_id": "$message" },
            },
        })
    }

    #[test]
    fn an_encrypted_message_is_only_changed_by_an_encrypted_edit() {
        let message = encrypted(&message());
        assert!(is_valid_edit(&message, &encrypted(&edit(ALICE))));
        assert!(!is_valid_edit(&message, &plain(&edit(ALICE))));
    }

    #[test]
    fn a_plain_message_is_changed_by_its_sender_alone() {
        let message = plain(&message());
        assert!(is_valid_edit(&message, &plain(&edit(ALICE))));
        assert!(!is_valid_edit(
            &message,
            &plain(&edit("@mallory:example.org"))
        ));
    }
}
