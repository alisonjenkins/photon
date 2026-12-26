//! Packs of custom emoji and stickers (MSC2545): the state events that hold them, and which the
//! account uses everywhere.
//!
//! Nothing is read of a pack here: its content is hostile input, which the core takes apart
//! within its limits.
//!
//! The sync does not bring these events, and a room's whole state can hold thousands of members.
//! So one request in the form of a sliding sync asks for these alone, for several rooms.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::sync::sync_events::msc4186;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;

use crate::SignedIn;

/// A pack's state event, by its name in the spec and by the one clients used before.
const PACK: &str = "m.room.image_pack";
const OLD_PACK: &str = "im.ponies.room_emotes";
/// The packs the account uses in every room, likewise.
const USED: &str = "m.image_pack.rooms";
const OLD_USED: &str = "im.ponies.emote_rooms";

/// How long the homeserver has to answer.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Which pack it is: the room it is in, and its state key there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackId {
    pub room_id: String,
    pub key: String,
}

/// A pack as it stands in its room.
#[derive(Clone, PartialEq, Eq)]
pub struct RawPack {
    pub id: PackId,
    /// Its event's content, as JSON.
    pub content: String,
}

// What a pack holds stays out of logs.
impl std::fmt::Debug for RawPack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawPack").finish_non_exhaustive()
    }
}

/// Why packs were not read.
#[derive(Debug, thiserror::Error)]
pub enum ImagePacksError {
    #[error("the homeserver did not send the packs")]
    Request(#[source] matrix_sdk::HttpError),
    #[error("the account's own list of packs was not read")]
    Used(#[source] matrix_sdk::Error),
}

#[derive(Deserialize)]
struct Event<'a> {
    #[serde(rename = "type")]
    event_type: String,
    state_key: String,
    #[serde(borrow)]
    content: &'a RawValue,
}

#[derive(Default, Deserialize)]
struct Used {
    #[serde(default)]
    rooms: BTreeMap<String, BTreeMap<String, IgnoredAny>>,
}

/// The packs in `rooms`, in the order of the rooms and then of the state keys. A room that is
/// not joined has none.
///
/// # Errors
/// [`ImagePacksError::Request`] when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "image_packs.read", skip_all, fields(session_id = %signed_in.session_id, rooms = rooms.len()))]
pub async fn image_packs(
    signed_in: &SignedIn,
    rooms: &[String],
) -> Result<Vec<RawPack>, ImagePacksError> {
    let rooms: Vec<OwnedRoomId> = rooms
        .iter()
        .filter_map(|room| RoomId::parse(room.as_str()).ok())
        .collect();
    if rooms.is_empty() {
        return Ok(Vec::new());
    }
    let mut asked = msc4186::request::RoomSubscription::default();
    asked.required_state = [PACK, OLD_PACK]
        .map(|name| (StateEventType::from(name), "*".to_owned()))
        .into();
    let mut request = msc4186::Request::new();
    // A connection of its own, so the app's sync goes on as it is.
    request.conn_id = Some("photon-packs".to_owned());
    request.timeout = Some(Duration::ZERO);
    request.room_subscriptions = rooms
        .iter()
        .map(|room| (room.clone(), asked.clone()))
        .collect();
    let answer = signed_in
        .client
        .send(request)
        .with_request_config(RequestConfig::new().disable_retry().timeout(TIMEOUT))
        .await
        .map_err(ImagePacksError::Request)?;
    let packs = rooms.iter().flat_map(|room| {
        let state = answer.rooms.get(room).map(|room| &room.required_state);
        packs_of(room, state.map(Vec::as_slice).unwrap_or_default())
    });
    let packs: Vec<RawPack> = packs.collect();
    tracing::debug!(packs = packs.len(), "image packs read");
    Ok(packs)
}

/// The packs among the state events `state` of `room`. The old name counts only in a room with
/// no pack of the new one.
fn packs_of(room: &RoomId, state: &[Raw<AnySyncStateEvent>]) -> Vec<RawPack> {
    let read = |name: &str| -> BTreeMap<String, String> {
        state
            .iter()
            .filter_map(|event| serde_json::from_str::<Event<'_>>(event.json().get()).ok())
            .filter(|event| event.event_type == name)
            .map(|event| (event.state_key, event.content.get().to_owned()))
            .collect()
    };
    let named = read(PACK);
    let packs = if named.is_empty() {
        read(OLD_PACK)
    } else {
        named
    };
    packs
        .into_iter()
        .map(|(key, content)| RawPack {
            id: PackId {
                room_id: room.to_string(),
                key,
            },
            content,
        })
        .collect()
}

/// The packs the account uses in every room.
///
/// # Errors
/// [`ImagePacksError::Used`] when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "image_packs.used", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn used_packs(signed_in: &SignedIn) -> Result<BTreeSet<PackId>, ImagePacksError> {
    let account = signed_in.client.account();
    for name in [USED, OLD_USED] {
        let kept = account
            .fetch_account_data(GlobalAccountDataEventType::from(name))
            .await
            .map_err(ImagePacksError::Used)?;
        if let Some(kept) = kept {
            return Ok(used_in(kept.json().get()));
        }
    }
    Ok(BTreeSet::new())
}

/// The packs in the list `content`; none when another client wrote something else there.
fn used_in(content: &str) -> BTreeSet<PackId> {
    let used: Used = serde_json::from_str(content).unwrap_or_default();
    used.rooms
        .into_iter()
        .flat_map(|(room_id, keys)| {
            keys.into_keys().map(move |key| PackId {
                room_id: room_id.clone(),
                key,
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use matrix_sdk::ruma::room_id;
    use serde_json::Value;
    use serde_json::json;

    use super::*;

    fn events(events: Value) -> Vec<Raw<AnySyncStateEvent>> {
        serde_json::from_value(events).expect("events")
    }

    fn keys(packs: &[RawPack]) -> Vec<&str> {
        packs.iter().map(|pack| pack.id.key.as_str()).collect()
    }

    #[test]
    fn the_old_name_counts_only_without_the_new_one() {
        let room = room_id!("!cats:example.org");
        let old = json!({ "type": OLD_PACK, "state_key": "old", "content": { "images": {} } });
        let new = json!({ "type": PACK, "state_key": "", "content": { "images": {} } });
        let other = json!({ "type": "m.room.name", "state_key": "", "content": {} });

        let both = events(json!([old, new, other]));
        assert_eq!(keys(&packs_of(room, &both)), [""]);
        let alone = events(json!([old, other]));
        assert_eq!(keys(&packs_of(room, &alone)), ["old"]);
        assert!(packs_of(room, &[]).is_empty());
    }

    #[test]
    fn the_list_of_used_packs_names_each_and_survives_nonsense() {
        let used = used_in(
            &json!({ "rooms": { "!a:x": { "": {}, "cats": { "later": 1 } }, "!b:x": {} } })
                .to_string(),
        );
        let used: Vec<_> = used
            .iter()
            .map(|id| (id.room_id.as_str(), id.key.as_str()))
            .collect();
        assert_eq!(used, [("!a:x", ""), ("!a:x", "cats")]);
        assert!(used_in("{\"rooms\": 3}").is_empty());
        assert!(used_in("[]").is_empty());
    }
}
