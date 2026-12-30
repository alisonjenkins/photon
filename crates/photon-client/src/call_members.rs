//! The call memberships of one room, read from the SDK's store and woken by sync.
//!
//! Decided overnight, review: a room event handler for state events wakes the reader, and the
//! reader then reads the store. The SDK runs handlers after a sync response is saved, so the
//! store already holds the event that woke it.
//!
//! Only someone joined to the room counts as in its call: the call's keys go to everyone listed
//! here, and a membership left behind by someone who left the room, or was removed from it,
//! still stands in the room's state. The member list is fetched once if the store's is not
//! complete; nothing else is asked of the homeserver.
//!
//! Matrix 2.0 clients keep their membership in sticky events instead of the room's state; those
//! are read and followed too, see [`crate::sticky_members`].

use photon_matrixrtc::call_lock;
use photon_matrixrtc::membership::MEMBERSHIP_EVENT_TYPES;
use futures_channel::mpsc::{UnboundedReceiver, unbounded};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use matrix_sdk::Client;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::{AnySyncStateEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, RoomId};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::sync::OnceLock;
use tokio::sync::Mutex;

use crate::call_lock::CallLockError;
use crate::call_lock::LockWatch;
use crate::sticky_members;
use crate::sticky_members::StickyWatch;

/// Why the call memberships could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallMemberReadError {
    #[error("the room id {0:?} is not valid")]
    BadRoomId(String),
    #[error("reading the room's call memberships from the store failed: {0}")]
    Store(String),
}

/// The type of the event that says who is in a room.
const ROOM_MEMBER: &str = "m.room.member";

/// The call membership state events of one room, and a wake for each sync that changes them.
/// Drop it to stop watching.
pub struct CallMemberWatch {
    client: Client,
    room_id: Result<OwnedRoomId, CallMemberReadError>,
    wakes: Mutex<UnboundedReceiver<()>>,
    sticky: StickyWatch,
    /// Follows the room's lock on its call: the watch of a call this device is in does.
    follows_lock: bool,
    /// That lock, from when the client knows the room.
    lock: OnceLock<LockWatch>,
    _handler: Option<EventHandlerDropGuard>,
}

impl std::fmt::Debug for CallMemberWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallMemberWatch")
            .field("room_id", &self.room_id)
            .finish_non_exhaustive()
    }
}

impl CallMemberWatch {
    /// Starts watching `room_id`. Memberships that sync delivers from now on wake
    /// [`Self::changed`]; those already in the store are in the first [`Self::events`].
    #[must_use]
    pub fn start(client: &Client, room_id: &str) -> Self {
        let (wake, wakes) = unbounded();
        let room_id =
            RoomId::parse(room_id).map_err(|_| CallMemberReadError::BadRoomId(room_id.to_owned()));
        let handler = room_id.as_ref().ok().map(|room_id| {
            let handle =
                client.add_room_event_handler(room_id, move |raw: Raw<AnySyncStateEvent>| {
                    let wake = wake.clone();
                    async move {
                        if changes_who_is_in_the_call(&raw) {
                            // The watch was dropped; its handler goes with it.
                            let _ = wake.unbounded_send(());
                        }
                    }
                });
            client.event_handler_drop_guard(handle)
        });
        let watch = Self {
            client: client.clone(),
            room_id,
            wakes: Mutex::new(wakes),
            sticky: StickyWatch::default(),
            follows_lock: false,
            lock: OnceLock::new(),
            _handler: handler,
        };
        watch.follow_sticky();
        watch
    }

    /// Also follows the lock on the room's call ([`photon_matrixrtc::call_lock`]): it is among
    /// the first [`Self::events`], unless the homeserver takes too long to say.
    #[must_use]
    pub fn with_lock(mut self) -> Self {
        self.follows_lock = true;
        self.follow_lock();
        self
    }

    /// The room's lock, followed from now on if it was not yet. `None` while the client does not
    /// know the room, as when the call is joined before the first sync.
    fn follow_lock(&self) -> Option<&LockWatch> {
        if !self.follows_lock {
            return None;
        }
        let room = self.room_id.as_ref().ok();
        let room = room.and_then(|room_id| self.client.get_room(room_id))?;
        Some(self.lock.get_or_init(|| LockWatch::start(&room)))
    }

    /// Writes the lock on the room's call.
    ///
    /// # Errors
    /// [`CallLockError`] when the homeserver does not take it: this account may not write it, or
    /// the request failed.
    pub async fn write_lock(&self, content: Value) -> Result<(), CallLockError> {
        let room = self.room_id.as_ref().ok();
        let room = room.and_then(|room_id| self.client.get_room(room_id));
        let room = room.ok_or(CallLockError::UnknownRoom)?;
        room.send_state_event_raw(&call_lock::event_type(), "", content.clone())
            .await?;
        if let Some(lock) = self.follow_lock() {
            lock.wrote(content);
        }
        Ok(())
    }

    /// Follow the room's sticky events once the client knows the room.
    fn follow_sticky(&self) {
        let room = self.room_id.as_ref().ok();
        if let Some(room) = room.and_then(|room_id| self.client.get_room(room_id)) {
            self.sticky.follow(&room);
        }
    }

    /// The room's call membership events, from its state in the store and its sticky events, as
    /// JSON (`type`, `state_key`,
    /// `sender`, `origin_server_ts`, `content`), of people joined to the room. A room the client
    /// does not know has none.
    ///
    /// # Errors
    /// [`CallMemberReadError`] when the room id is not valid or the store cannot be read.
    pub async fn events(&self) -> Result<Vec<Value>, CallMemberReadError> {
        let room_id = self.room_id.as_ref().map_err(Clone::clone)?;
        // Before the reading, so that nothing comes between the two unheard.
        self.follow_sticky();
        let lock = self.follow_lock();
        let Some(room) = self.client.get_room(room_id) else {
            return Ok(Vec::new());
        };
        let mut events = room_memberships(&room).await?;
        if let Some(lock) = lock {
            events.extend(lock.event().await);
        }
        Ok(events)
    }

    /// Whether `user_id` is joined to the room, as the store has it. `false` when that cannot be
    /// read.
    pub async fn is_in_room(&self, user_id: &str) -> bool {
        let room = self.room_id.as_ref().ok();
        let Some(room) = room.and_then(|room_id| self.client.get_room(room_id)) else {
            return false;
        };
        joined_among(&room, &[user_id])
            .await
            .is_ok_and(|joined| joined.contains(user_id))
    }

    /// Waits for the next sync that carries a call membership event for the room, or somebody
    /// joining or leaving the room itself. Several that
    /// arrived since the last call count as one. `false` once no more can come.
    pub async fn changed(&self) -> bool {
        let mut wakes = self.wakes.lock().await;
        let woken = {
            let state = std::pin::pin!(wakes.next());
            let sticky = std::pin::pin!(self.sticky.changed());
            let lock = std::pin::pin!(async {
                match self.lock.get() {
                    Some(lock) => lock.changed().await,
                    None => std::future::pending().await,
                }
            });
            match select(state, select(sticky, lock)).await {
                Either::Left((woken, _)) => woken.is_some(),
                Either::Right(_) => true,
            }
        };
        if !woken {
            return false;
        }
        while wakes.try_recv().is_ok() {}
        true
    }
}

/// The call membership events of `room`, from its state in the store and its sticky events, whose senders are joined to it, as
/// JSON; see [`CallMemberWatch::events`].
pub async fn room_memberships(room: &Room) -> Result<Vec<Value>, CallMemberReadError> {
    let mut events = Vec::new();
    for event_type in store_types() {
        let stored = room
            .get_state_events(event_type)
            .await
            .map_err(|error| CallMemberReadError::Store(error.to_string()))?;
        events.extend(stored.iter().filter_map(as_json));
    }
    events.extend(sticky_members::standing(room));
    only_joined(room, &mut events).await?;
    Ok(events)
}

/// Drops the events whose sender is not joined to `room`, or not known to be.
async fn only_joined(room: &Room, events: &mut Vec<Value>) -> Result<(), CallMemberReadError> {
    // Leaving a call empties its membership; those need no member list to be read.
    if events.iter().any(stands)
        && !room.are_members_synced()
        && let Err(error) = room.sync_members().await
    {
        tracing::warn!(%error, "the room's members could not be fetched; call members not known to be in the room are left out");
    }
    let senders: BTreeSet<&str> = events
        .iter()
        .filter(|event| stands(event))
        .filter_map(sender)
        .collect();
    let joined = joined_among(room, &senders.into_iter().collect::<Vec<_>>()).await?;
    let before = events.len();
    events.retain(|event| {
        !stands(event)
            || sender(event).is_some_and(|sender| joined.contains(sender))
    });
    let left_out = before.saturating_sub(events.len());
    if left_out > 0 {
        tracing::debug!(left_out, "call memberships of people not in the room are left out");
    }
    Ok(())
}

/// Those of `users` who are joined to `room`, as the store has it.
async fn joined_among(room: &Room, users: &[&str]) -> Result<HashSet<String>, CallMemberReadError> {
    let stored = stored_memberships(room, users).await?;
    let joined = stored.into_iter().filter(|(_, membership)| membership == "join");
    Ok(joined.map(|(user_id, _)| user_id).collect())
}

/// Those of `users` who the store says are not in `room` any more. Somebody it knows nothing of is
/// not among them: the member list of a room that was never opened has gaps.
pub async fn gone_among(room: &Room, users: &[OwnedUserId]) -> HashSet<String> {
    if users.is_empty() {
        return HashSet::new();
    }
    let users: Vec<&str> = users.iter().map(|user_id| user_id.as_str()).collect();
    let stored = stored_memberships(room, &users).await.unwrap_or_else(|error| {
        tracing::debug!(%error, "cannot read who left the room");
        Vec::new()
    });
    let gone = stored.into_iter().filter(|(_, membership)| membership != "join");
    gone.map(|(user_id, _)| user_id).collect()
}

/// The `m.room.member` membership of each of `users` that the store has, with whose it is.
async fn stored_memberships(
    room: &Room,
    users: &[&str],
) -> Result<Vec<(String, String)>, CallMemberReadError> {
    #[derive(Deserialize)]
    struct Member {
        state_key: String,
        content: Content,
    }
    #[derive(Deserialize)]
    struct Content {
        membership: String,
    }
    // Only the events, and all in one reading: the SDK's room member also reads their name,
    // everybody who shares it and the room's power levels, which adds up over the people of a
    // large call.
    let client = room.client();
    let members = client
        .state_store()
        .get_state_events_for_keys(room.room_id(), StateEventType::RoomMember, users)
        .await
        .map_err(|error| CallMemberReadError::Store(error.to_string()))?;
    Ok(members
        .iter()
        .filter_map(|member| {
            let json = match member {
                RawAnySyncOrStrippedState::Sync(raw) => raw.json(),
                RawAnySyncOrStrippedState::Stripped(raw) => raw.json(),
            };
            serde_json::from_str::<Member>(json.get()).ok()
        })
        .map(|member| (member.state_key, member.content.membership))
        .collect())
}

/// Whether a membership event says its sender is in the call, rather than that they left it.
fn stands(event: &Value) -> bool {
    event
        .get("content")
        .and_then(Value::as_object)
        .is_some_and(|content| !content.is_empty())
}

fn sender(event: &Value) -> Option<&str> {
    event.get("sender").and_then(Value::as_str)
}

/// The store keys to read. Ruma reads `m.call.member` as an alias of the MSC3401 type, so the
/// store keeps both under one key; asking for each would return those events twice.
fn store_types() -> Vec<StateEventType> {
    let mut types: Vec<StateEventType> = Vec::new();
    for event_type in MEMBERSHIP_EVENT_TYPES.map(StateEventType::from) {
        if !types.contains(&event_type) {
            types.push(event_type);
        }
    }
    types
}

fn changes_who_is_in_the_call(raw: &Raw<AnySyncStateEvent>) -> bool {
    matches!(
        raw.get_field::<String>("type"),
        Ok(Some(event_type)) if event_type == ROOM_MEMBER
            || MEMBERSHIP_EVENT_TYPES.contains(&event_type.as_str())
    )
}

/// A joined or left room's event as JSON. An invite's stripped state carries no membership.
fn as_json(stored: &RawAnySyncOrStrippedState) -> Option<Value> {
    match stored {
        RawAnySyncOrStrippedState::Sync(raw) => serde_json::from_str(raw.json().get()).ok(),
        RawAnySyncOrStrippedState::Stripped(_) => None,
    }
}
