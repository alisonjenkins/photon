//! What can be said of where a message came from, for lists that read messages outside a timeline.

use matrix_sdk::EncryptionState;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;

use crate::Decryption;
use crate::map_trust;

/// Whether `room` is encrypted. One whose state cannot be read counts as encrypted, so that its
/// plain messages are marked rather than trusted.
pub async fn is_encrypted(room: &Room) -> bool {
    room.latest_encryption_state()
        .await
        .map_or(true, |state| !matches!(state, EncryptionState::NotEncrypted))
}

/// How `event`, one that can be read, was sent in a room that is `encrypted` or not. The timeline
/// says the same of it.
pub fn sent_as(event: &TimelineEvent, encrypted: bool) -> Decryption {
    match event.encryption_info() {
        Some(info) => Decryption::Decrypted {
            trust: map_trust(info.verification_state.to_shield_state_lax().into()),
        },
        None if encrypted => Decryption::SentInClear,
        None => Decryption::Plain,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use matrix_sdk::ruma::serde::Raw;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_plain_message_is_only_right_in_a_room_without_encryption() {
        let plain = Raw::new(&json!({ "type": "m.room.message" })).expect("json");
        let plain = TimelineEvent::from_plaintext(plain.cast_unchecked());
        assert_eq!(sent_as(&plain, true), Decryption::SentInClear);
        assert_eq!(sent_as(&plain, false), Decryption::Plain);
    }
}
