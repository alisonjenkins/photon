//! Timing someone out of a room: they may read, and not write or join calls, until a time.
//!
//! Matrix has no such thing, so it is made of a power level below what anything in the room
//! needs, which the room itself enforces for every client. What to put back, and when, is kept
//! in this account's own data: every device of the account has it, and nobody else can write it
//! to make this account hand out power. The device that finds the time over puts the level back.

use std::collections::BTreeMap;

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::events::AnyGlobalAccountDataEventContent;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;

use crate::ModerationError;
use crate::SignedIn;

/// The type the list is kept under.
pub const TIMEOUTS_TYPE: &str = photon_types::extension_name!("timeouts");

/// Someone this account timed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeout {
    pub room_id: String,
    pub user_id: String,
    /// When it is over, in milliseconds since the Unix epoch.
    pub until: u64,
    /// The power level they have meanwhile. With another one, someone has decided otherwise.
    pub lowered: i64,
    /// The power level they get back; `None` for the room's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
}

/// The list as it is kept. Fields of a newer version are kept as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    people: Vec<Timeout>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

/// Everyone this account timed out.
///
/// # Errors
/// [`ModerationError::Request`] when the homeserver refuses or cannot be reached, and
/// [`ModerationError::Unreadable`] when what it keeps is not such a list.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.timeouts", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn timeouts(signed_in: &SignedIn) -> Result<Vec<Timeout>, ModerationError> {
    Ok(fetch(signed_in).await?.people)
}

/// End the timeouts that are over at `now`, and return those left: the ones still running, and
/// any the homeserver could not be asked about.
///
/// # Errors
/// As for [`timeouts`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.end_due_timeouts", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn end_due_timeouts(
    signed_in: &SignedIn,
    now: u64,
) -> Result<Vec<Timeout>, ModerationError> {
    let mut list = fetch(signed_in).await?;
    let (due, mut left): (Vec<_>, Vec<_>) =
        std::mem::take(&mut list.people).into_iter().partition(|one| one.until <= now);
    if due.is_empty() {
        return Ok(left);
    }
    for one in due {
        if let Err(error) = give_back(signed_in, &one).await {
            // Without the power for it any more, asking again would not help.
            let refused = is_refused(&error);
            tracing::warn!(%error, refused, "a timeout was not ended");
            if !refused {
                left.push(one);
            }
        }
    }
    list.people = left;
    if let Err(error) = put(signed_in, &list).await {
        // The next look finds their level changed, and only takes them off the list.
        tracing::warn!(%error, "ended timeouts stay on the list");
    }
    Ok(list.people)
}

/// Time `user` out of `room` until `until`, or change when a timeout of theirs is over.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn time_out(
    signed_in: &SignedIn,
    room: &Room,
    user: &OwnedUserId,
    until: u64,
) -> Result<(), ModerationError> {
    let mut levels = levels_of(room).await?;
    let mut list = fetch(signed_in).await?;
    let earlier = list.take(room.room_id().as_str(), user.as_str());
    let level = level_in(&levels, user.as_str());
    if let Some(earlier) = earlier.filter(|earlier| level == Some(earlier.lowered)) {
        list.people.push(Timeout { until, ..earlier });
        return put(signed_in, &list).await;
    }
    let lowered = below_all(&levels);
    list.people.push(Timeout {
        room_id: room.room_id().to_string(),
        user_id: user.to_string(),
        until,
        lowered,
        before: level,
    });
    // First on the list: a level lowered with nothing to say when it ends would stay.
    put(signed_in, &list).await?;
    set_level(&mut levels, user.as_str(), Some(lowered));
    if let Err(error) = send_levels(room, levels).await {
        list.take(room.room_id().as_str(), user.as_str());
        if let Err(error) = put(signed_in, &list).await {
            tracing::warn!(%error, "a timeout that did not start stays on the list");
        }
        return Err(error);
    }
    Ok(())
}

/// End the timeout of `user` in `room` now. Nothing happens when they have none.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn end_timeout(
    signed_in: &SignedIn,
    room: &Room,
    user: &OwnedUserId,
) -> Result<(), ModerationError> {
    let mut list = fetch(signed_in).await?;
    let Some(timeout) = list.take(room.room_id().as_str(), user.as_str()) else {
        return Ok(());
    };
    give_back(signed_in, &timeout).await?;
    put(signed_in, &list).await
}

/// Give the person of `timeout` the level they had, unless someone has given them another.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn give_back(signed_in: &SignedIn, timeout: &Timeout) -> Result<(), ModerationError> {
    let room = RoomId::parse(&timeout.room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id));
    let Some(room) = room else {
        // Not in the room any more, so with no say in it.
        return Ok(());
    };
    let mut levels = levels_of(&room).await?;
    if level_in(&levels, &timeout.user_id) != Some(timeout.lowered) {
        tracing::info!("their level was changed meanwhile; leaving it");
        return Ok(());
    }
    set_level(&mut levels, &timeout.user_id, timeout.before);
    send_levels(&room, levels).await
}

fn is_refused(error: &ModerationError) -> bool {
    let ModerationError::Request(error) = error else {
        return false;
    };
    error
        .as_client_api_error()
        .is_some_and(|error| error.status_code.as_u16() == 403)
}

impl List {
    /// Take the timeout of `user_id` in `room_id` off the list.
    fn take(&mut self, room_id: &str, user_id: &str) -> Option<Timeout> {
        let mut people = self.people.iter();
        let at = people.position(|one| one.room_id == room_id && one.user_id == user_id)?;
        Some(self.people.remove(at))
    }
}

/// The power levels of `room` as the homeserver has them now: they are written back whole, and
/// sync may not have brought the last change. They stay as JSON, to lose no field.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn levels_of(room: &Room) -> Result<Map<String, Value>, ModerationError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomPowerLevels,
        String::new(),
    );
    let answer = room.client().send(request).await;
    let answer = answer.map_err(|error| ModerationError::Request(error.into()))?;
    serde_json::from_str(answer.event_or_content.get()).map_err(ModerationError::Unreadable)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn send_levels(room: &Room, levels: Map<String, Value>) -> Result<(), ModerationError> {
    room.send_state_event_raw("m.room.power_levels", "", Value::Object(levels))
        .await
        .map(|_| ())
        .map_err(ModerationError::Request)
}

/// A level; old rooms have some as text.
fn number(level: &Value) -> Option<i64> {
    level.as_i64().or_else(|| level.as_str()?.trim().parse().ok())
}

/// The level `levels` give `user` by name.
fn level_in(levels: &Map<String, Value>, user: &str) -> Option<i64> {
    number(levels.get("users")?.get(user)?)
}

/// A level that nothing in the room is allowed at.
fn below_all(levels: &Map<String, Value>) -> i64 {
    let events = levels.get("events").and_then(Value::as_object);
    let events = events.into_iter().flat_map(|events| events.values());
    let defaults = ["events_default", "state_default", "users_default"];
    let defaults = defaults.into_iter().filter_map(|name| levels.get(name));
    events
        .chain(defaults)
        .filter_map(number)
        .fold(0, i64::min)
        .saturating_sub(1)
}

/// Give `user` the level `level`, or with `None` the room's default.
fn set_level(levels: &mut Map<String, Value>, user: &str, level: Option<i64>) {
    let users = levels
        .entry("users")
        .or_insert_with(|| Value::Object(Map::new()));
    if let Some(users) = users.as_object_mut() {
        match level {
            Some(level) => users.insert(user.to_owned(), level.into()),
            None => users.remove(user),
        };
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn fetch(signed_in: &SignedIn) -> Result<List, ModerationError> {
    signed_in
        .client
        .account()
        .fetch_account_data(GlobalAccountDataEventType::from(TIMEOUTS_TYPE))
        .await
        .map_err(ModerationError::Request)?
        .map(|list| list.deserialize_as_unchecked::<List>())
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(ModerationError::Unreadable)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn put(signed_in: &SignedIn, list: &List) -> Result<(), ModerationError> {
    let content = Raw::new(list)
        .map_err(ModerationError::Unreadable)?
        .cast_unchecked::<AnyGlobalAccountDataEventContent>();
    signed_in
        .client
        .account()
        .set_account_data_raw(GlobalAccountDataEventType::from(TIMEOUTS_TYPE), content)
        .await
        .map_err(ModerationError::Request)?;
    tracing::info!(people = list.people.len(), "changed who is timed out");
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn levels(content: &Value) -> Map<String, Value> {
        content.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn the_level_is_below_whatever_the_room_allows() {
        assert_eq!(below_all(&levels(&json!({}))), -1);
        assert_eq!(below_all(&levels(&json!({ "events_default": 50 }))), -1);
        let low = json!({ "events_default": 0, "events": { "m.reaction": -5, "x": "-7" } });
        assert_eq!(below_all(&levels(&low)), -8);
    }

    #[test]
    fn a_level_is_set_and_given_back_beside_the_rest() {
        let start = json!({ "users": { "@a:x": 100 }, "notifications": { "room": 50 }, "new": 1 });
        let mut changed = levels(&start);
        set_level(&mut changed, "@b:x", Some(-1));
        assert_eq!(level_in(&changed, "@b:x"), Some(-1));
        set_level(&mut changed, "@b:x", None);
        assert_eq!(Value::Object(changed), start);
    }
}
