//! Asking again for the key of a message that will not decrypt.
//!
//! The key backup is asked first, as another session may have saved the key since. Then the
//! account's other sessions are asked. The SDK asks them by itself, but only once for each key,
//! so a session that was off for too long, or was verified only later, never answers.

use std::collections::BTreeMap;

use matrix_sdk::HttpError;
use matrix_sdk::Room;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::TransactionId;
use matrix_sdk::ruma::api::client::to_device::send_event_to_device::v3::Request;
use matrix_sdk::ruma::events::AnyToDeviceEventContent;
use matrix_sdk::ruma::events::ToDeviceEventType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::to_device::DeviceIdOrAllDevices;
use serde_json::Value;
use serde_json::json;

use crate::SignedIn;
use crate::TimelineError;
use crate::key_backfill::Fetched;
use crate::timeline::fetch_room_key;

const MEGOLM: &str = "m.megolm.v1.aes-sha2";

/// What came of asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAsked {
    /// The key is here now; the message shows once the timeline has decrypted it.
    Found,
    /// The backup has no such key. The account's other sessions were asked for it, and the
    /// message shows if one of them sends it.
    Asked,
}

/// Ask again for the key of the message `event_id` in the room `room_id`.
///
/// # Errors
/// [`TimelineError`] when the ids are malformed, or the message is not one that a key opens;
/// [`TimelineError::AskForKey`] when the other sessions could not be asked.
#[tracing::instrument(name = "key.ask_again", skip_all, fields(room_id, event_id, session_id = %signed_in.session_id))]
pub async fn ask_for_key(
    signed_in: &SignedIn,
    room_id: &str,
    event_id: &str,
) -> Result<KeyAsked, TimelineError> {
    let id = RoomId::parse(room_id).map_err(|source| TimelineError::InvalidRoomId {
        room_id: room_id.to_owned(),
        source,
    })?;
    let event = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
        event_id: event_id.to_owned(),
        source,
    })?;
    let room = signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| TimelineError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let found = room
        .load_or_fetch_event(&event, None)
        .await
        .map_err(|source| TimelineError::FindEvent {
            room_id: room_id.to_owned(),
            event_id: event_id.to_owned(),
            source: Box::new(source),
        })?;
    let Some(key) = found
        .raw()
        .deserialize_as_unchecked::<Value>()
        .ok()
        .as_ref()
        .and_then(|event| key_of(event, room_id))
    else {
        // Decrypted in the meantime.
        return Ok(KeyAsked::Found);
    };
    if let Some(session) = key.get("session_id").and_then(Value::as_str)
        && fetch_room_key(&room, session).await == Fetched::Imported
    {
        tracing::info!("the key backup had the key");
        return Ok(KeyAsked::Found);
    }
    ask_own_sessions(&room, &key)
        .await
        .map_err(|source| TimelineError::AskForKey {
            room_id: room_id.to_owned(),
            source: Box::new(source),
        })?;
    tracing::info!("the account's other sessions were asked for the key");
    Ok(KeyAsked::Asked)
}

/// How a key request names the key of the encrypted `event`; `None` when it is not encrypted.
fn key_of(event: &Value, room_id: &str) -> Option<Value> {
    let content = event.get("content")?;
    let algorithm = content.get("algorithm")?.as_str()?;
    let session = content.get("session_id")?.as_str()?;
    if algorithm != MEGOLM {
        return None;
    }
    let mut key = json!({
        "algorithm": algorithm,
        "room_id": room_id,
        "session_id": session,
    });
    // Older clients still look at it.
    if let (Some(key), Some(sender)) = (key.as_object_mut(), content.get("sender_key")) {
        key.insert("sender_key".to_owned(), sender.clone());
    }
    Some(key)
}

/// Send every session of the account a request for `key`, under an id of its own: a session
/// answers an id only once.
async fn ask_own_sessions(room: &Room, key: &Value) -> Result<(), HttpError> {
    let client = room.client();
    let (Some(user), Some(device)) = (client.user_id(), client.device_id()) else {
        return Ok(());
    };
    let id = TransactionId::new();
    let content = json!({
        "action": "request",
        "body": key,
        "request_id": id,
        "requesting_device_id": device,
    });
    let content = Raw::new(&content)
        .map_err(|error| HttpError::IntoHttp(error.into()))?
        .cast_unchecked::<AnyToDeviceEventContent>();
    let everywhere = BTreeMap::from([(DeviceIdOrAllDevices::AllDevices, content)]);
    let messages = BTreeMap::from([(user.to_owned(), everywhere)]);
    client
        .send(Request::new_raw(
            ToDeviceEventType::RoomKeyRequest,
            id,
            messages,
        ))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_the_key_of_an_encrypted_message_only() {
        let event = |algorithm| {
            json!({ "content": {
                "algorithm": algorithm,
                "ciphertext": "AwgA",
                "sender_key": "curve",
                "session_id": "SESSION",
            }})
        };
        assert_eq!(
            key_of(&event(MEGOLM), "!room:example.org"),
            Some(json!({
                "algorithm": MEGOLM,
                "room_id": "!room:example.org",
                "sender_key": "curve",
                "session_id": "SESSION",
            }))
        );
        assert_eq!(key_of(&event("m.other"), "!room:example.org"), None);
        let clear = json!({ "content": { "body": "hello" } });
        assert_eq!(key_of(&clear, "!room:example.org"), None);
    }
}
