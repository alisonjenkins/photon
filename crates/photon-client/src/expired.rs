//! Deleting this device's own copies of messages that a room's auto-delete took away.
//!
//! The homeserver deletes them for everyone, but what was read here stays in the SDK's store, in
//! the search index and among the pictures. The SDK cannot drop single messages from its store,
//! so a room that holds expired ones is emptied, and its newest messages are read again.

use std::collections::BTreeSet;
use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::event_cache::EventCache;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::sleep::sleep;
use matrix_sdk_base::RoomInfoNotableUpdateReasons;
use matrix_sdk_base::cross_process_lock::MappedCrossProcessLockState;
use matrix_sdk_base::latest_event::LatestEventValue;
use photon_platform::MaybeSend;
use photon_platform::MaybeSync;
use serde_json::Value;
use serde_json::json;

use crate::SignedIn;
use crate::keeping::keeping;
use crate::rooms::TaskGuard;
use crate::rooms::spawn_guarded;

/// How many messages are read again in a room that was emptied.
const READ_AGAIN: u16 = 50;

/// How long after the start the first look is: once the rooms are in and one has been opened.
const FIRST: Duration = Duration::from_secs(150);

/// Between two looks through every room. Messages may stay here that much longer than their
/// room keeps them.
const EVERY: Duration = Duration::from_hours(6);

/// Between two looks at whether an open room was closed.
const LOOK_AGAIN: Duration = Duration::from_mins(5);

/// Runs [`forget_expired`] now and then, until it is dropped.
#[derive(Debug)]
pub struct ForgetExpired(#[expect(dead_code, reason = "stops the work when dropped")] TaskGuard);

impl ForgetExpired {
    /// Start for the account `signed_in`, whose rooms with a timeline in use `is_open` names.
    #[must_use]
    pub fn start(
        signed_in: SignedIn,
        is_open: impl Fn(&RoomId) -> bool + MaybeSend + MaybeSync + 'static,
    ) -> Self {
        Self(spawn_guarded(async move {
            sleep(FIRST).await;
            loop {
                let mut open = forget_expired(&signed_in, None, &is_open).await;
                let mut left = EVERY;
                while !open.is_empty() && left > LOOK_AGAIN {
                    sleep(LOOK_AGAIN).await;
                    left = left.saturating_sub(LOOK_AGAIN);
                    let still_open = |id: &String| RoomId::parse(id).is_ok_and(|id| is_open(&id));
                    // Asks the homeserver nothing while every one of them is open.
                    if !open.iter().all(still_open) {
                        open = forget_expired(&signed_in, Some(&open), &is_open).await;
                    }
                }
                sleep(left).await;
            }
        }))
    }
}

/// Why a room's old messages are still here.
#[derive(Debug, thiserror::Error)]
enum ForgetError {
    #[error("the messages kept on this device could not be read")]
    Store(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("the messages kept on this device could not be deleted")]
    Cache(#[from] matrix_sdk::event_cache::EventCacheError),
    #[error("the room's newest message could not be deleted")]
    Newest(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("old messages could not be deleted from the search")]
    Index(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Delete what this device keeps of messages older than their room keeps them.
///
/// Looks in the joined rooms, or only in those of `among`. Returns the rooms that were left out
/// as they are open: their timelines would hear of nothing new. Call again with those once they
/// are closed.
///
/// Nothing is deleted on a guess: a room is left alone unless the homeserver says that it
/// deletes messages there, and after how long.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "expired.forget", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn forget_expired(
    signed_in: &SignedIn,
    among: Option<&[String]>,
    is_open: impl Fn(&RoomId) -> bool + MaybeSend + MaybeSync,
) -> Vec<String> {
    let client = &signed_in.client;
    let Some(events) = client.event_cache() else {
        return Vec::new();
    };
    if !matches!(client.retention_configuration().await, Ok(Some(_))) {
        tracing::debug!("the homeserver does not say that it deletes old messages");
        return Vec::new();
    }
    let mut open = Vec::new();
    let mut deleted = 0_usize;
    for room in client.joined_rooms() {
        let id = room.room_id();
        if among.is_some_and(|among| !among.iter().any(|wanted| wanted == id.as_str())) {
            continue;
        }
        if is_open(id) {
            open.push(id.to_string());
            continue;
        }
        let Some(age) = keeping(&room, None).await.and_then(|keeping| keeping.real) else {
            continue;
        };
        match forget(client, events, &room, age, &is_open).await {
            Ok(Some(gone)) => deleted = deleted.saturating_add(gone),
            Ok(None) => open.push(id.to_string()),
            Err(error) => {
                tracing::warn!(%error, cause = ?std::error::Error::source(&error), room_id = %id, "old messages were not deleted here");
            }
        }
    }
    tracing::info!(deleted, open = open.len(), "old messages were deleted here");
    open
}

/// Delete what is older than `age` in `room`. Returns how many messages that was, or `None`
/// when the room was opened meanwhile.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn forget(
    client: &Client,
    events: &EventCache,
    room: &Room,
    age: Duration,
    is_open: impl Fn(&RoomId) -> bool + MaybeSend + MaybeSync,
) -> Result<Option<usize>, ForgetError> {
    let now = u64::from(MilliSecondsSinceUnixEpoch::now().get());
    let until = now.saturating_sub(u64::try_from(age.as_millis()).unwrap_or(u64::MAX));
    let old = older_than(client, room, until).await?;
    #[cfg(not(target_arch = "wasm32"))]
    index::forget(events, room, &old, until).await?;
    for picture in old.iter().flat_map(files) {
        if let Err(error) = client.media().remove_media_content_for_uri(&picture).await {
            tracing::warn!(%error, room_id = %room.room_id(), "an old picture was not deleted here");
        }
    }
    if !old.is_empty() {
        if is_open(room.room_id()) {
            return Ok(None);
        }
        events.forget_room(room.room_id()).await?;
        read_again(events, room, until).await;
    }
    forget_newest(room, until).await?;
    Ok(Some(old.len()))
}

/// The messages of `room` kept here that were sent before `until`. What was changed about the
/// room itself is not among them: homeservers keep that.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn older_than(
    client: &Client,
    room: &Room,
    until: u64,
) -> Result<Vec<TimelineEvent>, ForgetError> {
    let store = client.event_cache_store().lock().await;
    let (MappedCrossProcessLockState::Clean(store) | MappedCrossProcessLockState::Dirty(store)) =
        store.map_err(|error| ForgetError::Store(error.into()))?;
    store
        .find_events_with_state_key_before_timestamp(room.room_id(), None, until)
        .await
        .map_err(|error| ForgetError::Store(error.into()))
}

/// Read the newest messages of the emptied `room`, for the room list and for its next opening.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn read_again(events: &EventCache, room: &Room, until: u64) {
    let read = async {
        let (cache, _running) = events.room(room.room_id()).await?;
        let page = cache.pagination().run_backwards_once(READ_AGAIN).await?;
        // A homeserver may take a while to delete what it no longer keeps.
        if page.events.iter().any(|event| is_old_message(event, until)) {
            events.forget_room(room.room_id()).await?;
        }
        Ok::<_, matrix_sdk::event_cache::EventCacheError>(())
    };
    if let Err(error) = read.await {
        // They are read when the room is opened.
        tracing::debug!(%error, room_id = %room.room_id(), "the newest messages were not read again");
    }
}

fn is_old_message(event: &TimelineEvent, until: u64) -> bool {
    let is_state = matches!(event.raw().get_field::<Value>("state_key"), Ok(Some(_)));
    !is_state
        && event
            .timestamp()
            .is_some_and(|sent| u64::from(sent.get()) < until)
}

/// The room's own record holds its newest message too. Leave only who sent it and when, which
/// keeps the room's place in the list.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn forget_newest(room: &Room, until: u64) -> Result<(), ForgetError> {
    let LatestEventValue::Remote(newest) = room.latest_event() else {
        return Ok(());
    };
    if !is_old_message(&newest, until) {
        return Ok(());
    }
    let Some(emptied) = emptied(&newest) else {
        return Ok(());
    };
    room.update_and_save_room_info(|mut info| {
        info.set_latest_event(LatestEventValue::Remote(emptied));
        (info, RoomInfoNotableUpdateReasons::empty())
    })
    .await
    .map_err(|error| ForgetError::Newest(error.into()))
}

/// `event` as it is once deleted; `None` when it is that already.
fn emptied(event: &TimelineEvent) -> Option<TimelineEvent> {
    let whole = event.raw().deserialize_as::<Value>().ok()?;
    let deleted = whole.pointer("/unsigned/redacted_because").is_some();
    let id = event.event_id().filter(|_| !deleted)?;
    let sender = whole.get("sender")?;
    let sent = whole.get("origin_server_ts")?;
    let left = json!({
        "type": whole.get("type")?,
        "event_id": id,
        "sender": sender,
        "origin_server_ts": sent,
        "content": {},
        "unsigned": { "redacted_because": deletion(id, sender, sent) },
    });
    Some(TimelineEvent::from_plaintext(raw(&left)?))
}

/// The deletion of the message `id`, as it would come from the homeserver.
fn deletion(id: &EventId, sender: &Value, sent: &Value) -> Value {
    json!({
        "type": "m.room.redaction",
        "event_id": "$expired",
        "sender": sender,
        "origin_server_ts": sent,
        "redacts": id,
        "content": { "redacts": id },
    })
}

fn raw(event: &Value) -> Option<Raw<AnySyncTimelineEvent>> {
    Raw::new(event).ok().map(Raw::cast_unchecked)
}

/// The files `event` shares: pictures, their small versions and the rest.
fn files(event: &TimelineEvent) -> BTreeSet<OwnedMxcUri> {
    let mut found = BTreeSet::new();
    let content = event.raw().get_field::<Value>("content").ok().flatten();
    let mut left: Vec<Value> = content.into_iter().collect();
    while let Some(part) = left.pop() {
        match part {
            Value::String(text) if text.starts_with("mxc://") => {
                found.insert(OwnedMxcUri::from(text));
            }
            Value::Array(parts) => left.extend(parts),
            Value::Object(parts) => left.extend(parts.into_values()),
            _ => {}
        }
    }
    found
}

#[cfg(not(target_arch = "wasm32"))]
mod index {
    //! The search index, which can only be told of a deletion.

    use std::collections::BTreeSet;
    use std::collections::HashMap;

    use matrix_sdk::Room;
    use matrix_sdk::deserialized_responses::TimelineEvent;
    use matrix_sdk::event_cache::EventCache;
    use matrix_sdk::ruma::OwnedEventId;
    use matrix_sdk::ruma::events::room::message::Relation;
    use serde_json::json;

    use super::ForgetError;
    use super::deletion;
    use super::raw;
    use crate::search::SearchQuery;
    use crate::search::index_query;
    use crate::search::message_of;

    /// The most messages deleted in a room at once; the rest go the next time.
    const MOST: usize = 10_000;

    /// Delete the messages of `room` sent before `until`. `old` holds those the store has.
    pub(super) async fn forget(
        events: &EventCache,
        room: &Room,
        old: &[TimelineEvent],
        until: u64,
    ) -> Result<(), ForgetError> {
        let asked = index_query(&SearchQuery {
            until_ms: Some(until),
            ..SearchQuery::default()
        });
        let Some(asked) = asked else {
            return Ok(());
        };
        let found = room
            .search(&asked, MOST, None)
            .await
            .map_err(|error| ForgetError::Index(error.into()))?;
        if found.events.is_empty() {
            return Ok(());
        }
        // The index names an edited message by its edit, and deletes it by its own id.
        let edited: HashMap<OwnedEventId, OwnedEventId> = old
            .iter()
            .filter_map(message_of)
            .filter_map(|message| match message.content.relates_to {
                Some(Relation::Replacement(edit)) => Some((message.event_id, edit.event_id)),
                _ => None,
            })
            .collect();
        let gone: BTreeSet<OwnedEventId> = found
            .events
            .into_iter()
            .map(|(_, id)| edited.get(&id).cloned().unwrap_or(id))
            .collect();
        let (sender, sent) = (json!(room.own_user_id()), json!(until));
        let deletions = gone
            .iter()
            .filter_map(|id| raw(&deletion(id, &sender, &sent)))
            .map(TimelineEvent::from_plaintext);
        let (cache, _running) = events.room(room.room_id()).await?;
        let rules = room.clone_info().room_version_rules_or_default().redaction;
        room.client()
            .search_index()
            .lock()
            .await
            .bulk_handle_timeline_event(deletions, &cache, room.room_id(), &rules)
            .await
            .map_err(|error| ForgetError::Index(error.into()))
    }
}
