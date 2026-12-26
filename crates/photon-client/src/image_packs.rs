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
use serde_json::Map;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::SignedIn;

/// A pack's state event, by its name in the spec and by the one clients used before.
pub const PACK: &str = "m.room.image_pack";
pub const OLD_PACK: &str = "im.ponies.room_emotes";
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
    #[error("the account's own list of packs was not kept")]
    Keep(#[source] matrix_sdk::Error),
    #[error("the account's own list of packs was not written")]
    Write(#[source] serde_json::Error),
}

#[derive(Deserialize)]
struct Event<'a> {
    #[serde(rename = "type")]
    kind: String,
    state_key: String,
    /// When it was set, in milliseconds, as the homeserver of who set it says.
    #[serde(default)]
    origin_server_ts: u64,
    #[serde(borrow)]
    content: &'a RawValue,
}

#[derive(Default, Deserialize)]
struct Used {
    #[serde(default)]
    rooms: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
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

/// The packs among the state events `state` of `room`. Of two with one key the one set last
/// counts, as another app may know one of the names only. The new name comes first when both were
/// set at once.
fn packs_of(room: &RoomId, state: &[Raw<AnySyncStateEvent>]) -> Vec<RawPack> {
    let mut packs: BTreeMap<String, ((u64, bool), &RawValue)> = BTreeMap::new();
    for event in state {
        let Ok(event) = serde_json::from_str::<Event<'_>>(event.json().get()) else {
            continue;
        };
        if event.kind != PACK && event.kind != OLD_PACK {
            continue;
        }
        let set = (event.origin_server_ts, event.kind == PACK);
        let held = packs.get(&event.state_key);
        if held.is_none_or(|(before, _)| *before < set) {
            packs.insert(event.state_key, (set, event.content));
        }
    }
    packs
        .into_iter()
        .map(|(key, (_, content))| RawPack {
            id: PackId {
                room_id: room.to_string(),
                key,
            },
            content: content.get().to_owned(),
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
    let list = used_list(signed_in).await?;
    Ok(list.as_deref().map(used_in).unwrap_or_default())
}

/// The list of packs the account uses in every room, as it is kept, by its new name or else by
/// the old one.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn used_list(signed_in: &SignedIn) -> Result<Option<String>, ImagePacksError> {
    let account = signed_in.client.account();
    for name in [USED, OLD_USED] {
        let kept = account
            .fetch_account_data(GlobalAccountDataEventType::from(name))
            .await
            .map_err(ImagePacksError::Used)?;
        if let Some(kept) = kept {
            return Ok(Some(kept.json().get().to_owned()));
        }
    }
    Ok(None)
}

/// Use the pack `id` in every room, or stop that. It is kept for the account's other devices.
///
/// # Errors
/// [`ImagePacksError::Used`] or [`ImagePacksError::Keep`] when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "image_packs.use", skip_all, fields(session_id = %signed_in.session_id, on))]
pub async fn use_pack(signed_in: &SignedIn, id: &PackId, on: bool) -> Result<(), ImagePacksError> {
    let list = used_list(signed_in).await?;
    let Some(changed) = with_used(list.as_deref(), id, on) else {
        return Ok(());
    };
    let content = Raw::new(&changed).map_err(ImagePacksError::Write)?.cast_unchecked();
    let account = signed_in.client.account();
    account
        .set_account_data_raw(GlobalAccountDataEventType::from(USED), content)
        .await
        .map_err(ImagePacksError::Keep)?;
    Ok(())
}

/// `list` with the pack `id` in it or not, and all else in it as it was. `None` when it says so
/// already.
fn with_used(list: Option<&str>, id: &PackId, on: bool) -> Option<Map<String, Value>> {
    let object = |value: &mut Value| match value.take() {
        Value::Object(object) => object,
        _ => Map::new(),
    };
    let mut list = list.and_then(|list| serde_json::from_str(list).ok());
    let mut list = list.as_mut().map(object).unwrap_or_default();
    let mut rooms = list.get_mut("rooms").map(object).unwrap_or_default();
    let mut room = rooms.get_mut(&id.room_id).map(object).unwrap_or_default();
    if room.contains_key(&id.key) == on {
        return None;
    }
    if on {
        room.insert(id.key.clone(), Value::Object(Map::new()));
    } else {
        room.remove(&id.key);
    }
    if room.is_empty() {
        rooms.remove(&id.room_id);
    } else {
        rooms.insert(id.room_id.clone(), Value::Object(room));
    }
    list.insert("rooms".to_owned(), Value::Object(rooms));
    Some(list)
}

/// The packs in the list `content`; none when another client wrote something else there.
fn used_in(content: &str) -> BTreeSet<PackId> {
    let used: Used = serde_json::from_str(content).unwrap_or_default();
    used.rooms
        .into_iter()
        .flat_map(|(room_id, keys)| {
            keys.into_iter().map(move |(key, _)| PackId {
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
    use serde_json::json;

    use super::*;

    fn events(events: Value) -> Vec<Raw<AnySyncStateEvent>> {
        serde_json::from_value(events).expect("events")
    }

    fn keys(packs: &[RawPack]) -> Vec<&str> {
        packs.iter().map(|pack| pack.id.key.as_str()).collect()
    }

    #[test]
    fn of_a_pack_by_both_names_the_one_set_last_counts() {
        let room = room_id!("!cats:example.org");
        let at = |kind: &str, when: u64, content: Value| {
            json!({ "type": kind, "state_key": "old", "origin_server_ts": when, "content": content })
        };
        let old = at(OLD_PACK, 2, json!({ "images": {} }));
        let new = json!({ "type": PACK, "state_key": "", "content": { "images": {} } });
        let other = json!({ "type": "m.room.name", "state_key": "", "content": {} });

        let both = events(json!([old, new, other]));
        assert_eq!(keys(&packs_of(room, &both)), ["", "old"]);
        for (gone_at, expected) in [(1, r#"{"images":{}}"#), (2, "{}"), (3, "{}")] {
            let gone = at(PACK, gone_at, json!({}));
            for either_way in [json!([old, gone]), json!([gone, old])] {
                let packs = packs_of(room, &events(either_way));
                let held: Vec<_> = packs.iter().map(|pack| &*pack.content).collect();
                assert_eq!(held, [expected]);
            }
        }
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

    #[test]
    fn a_pack_goes_in_and_out_of_the_list_and_the_rest_stays() {
        let id = |room: &str, key: &str| PackId {
            room_id: room.to_owned(),
            key: key.to_owned(),
        };
        let list = json!({ "rooms": { "!a:x": { "cats": { "later": 1 } } }, "more": 2 }).to_string();
        let with = |list: Option<&str>, id: &PackId, on: bool| {
            with_used(list, id, on).map(Value::Object)
        };
        assert_eq!(
            with(Some(&list), &id("!a:x", ""), true),
            Some(json!({ "rooms": { "!a:x": { "": {}, "cats": { "later": 1 } } }, "more": 2 }))
        );
        assert_eq!(
            with(Some(&list), &id("!a:x", "cats"), false),
            Some(json!({ "rooms": {}, "more": 2 }))
        );
        assert_eq!(with(Some(&list), &id("!a:x", "cats"), true), None);
        assert_eq!(with(None, &id("!a:x", "cats"), false), None);
        let first = Some(json!({ "rooms": { "!a:x": { "cats": {} } } }));
        for odd in [None, Some("[]"), Some("{\"rooms\": 3}")] {
            assert_eq!(with(odd, &id("!a:x", "cats"), true), first);
        }
    }
}
