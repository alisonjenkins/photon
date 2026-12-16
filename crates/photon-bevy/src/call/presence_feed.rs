//! Keeps [`CallPresence`] current for the open room.
//!
//! Decided overnight, review: while a room is open the feed watches the room's call memberships
//! as sync stores them, through [`PresenceFeed`], the same feed the running call uses
//! ([`super::participants::SyncParticipants`]). It reads again when sync delivers a membership
//! event, so a join or a leave (an emptied event) shows as soon as it syncs, and when the first
//! membership it counted expires, so a member who stopped refreshing drops out on time. One watch
//! runs per open room; opening another room, or closing the room, stops it.
//!
//! A failed read keeps the last count. A store blip should not flip the hint to "start a call";
//! the next good read replaces it.

use std::sync::{Arc, PoisonError};

use bevy::prelude::*;
use futures_util::future::{AbortHandle, abortable};

pub use photon_core::call::presence_feed::{
    ClientPresence, PresenceFeed, PresenceReading, PresenceSlot, RoomParticipants, watch,
};

use super::presence::CallPresence;
use crate::client_bridge::RoomOpenState;
use crate::runtime::AsyncBridge;

/// The watch task of the open room. Dropping it stops the task.
struct Watcher {
    room_id: String,
    task: AbortHandle,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Resource)]
struct PresenceWatch {
    feed: Arc<dyn PresenceFeed>,
    slot: PresenceSlot,
    active: Option<Watcher>,
}

/// Registers [`CallPresence`] and the systems that keep it current. Add
/// [`crate::runtime::RuntimePlugin`] too: without the async bridge nothing is watched.
pub struct CallPresencePlugin {
    feed: Arc<dyn PresenceFeed>,
}

impl CallPresencePlugin {
    #[must_use]
    pub fn new(feed: impl PresenceFeed) -> Self {
        Self {
            feed: Arc::new(feed),
        }
    }
}

impl Plugin for CallPresencePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CallPresence>()
            .init_resource::<RoomOpenState>()
            .insert_resource(PresenceWatch {
                feed: Arc::clone(&self.feed),
                slot: PresenceSlot::default(),
                active: None,
            })
            .add_systems(Update, (follow_room, publish).chain());
    }
}

#[allow(clippy::needless_pass_by_value)]
fn follow_room(
    room: Res<RoomOpenState>,
    mut watching: ResMut<PresenceWatch>,
    mut presence: ResMut<CallPresence>,
    bridge: Option<Res<AsyncBridge>>,
) {
    // A room still loading its messages counts: the call button shows by then, and needs to
    // say whether a call is going. Its watch carries on once the room has opened.
    let wanted = match &*room {
        RoomOpenState::Open(opened) => Some(opened.room_id.as_str()),
        RoomOpenState::Opening { room_id } => Some(room_id.as_str()),
        _ => None,
    };
    if watching.active.as_ref().map(|w| w.room_id.as_str()) == wanted {
        return;
    }
    // Dropping the old watcher stops it.
    watching.active = None;
    *watching.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
    if *presence != CallPresence::default() {
        *presence = CallPresence::default();
    }
    let Some(room_id) = wanted else { return };
    let Some(bridge) = bridge.as_deref() else {
        tracing::warn!(%room_id, "not watching the room's call: the async bridge is not running");
        return;
    };
    let participants = match watching.feed.watch(room_id) {
        Ok(participants) => participants,
        Err(error) => {
            tracing::warn!(%error, %room_id, "not watching the room's call");
            return;
        }
    };
    let (task, handle) = abortable(watch(
        participants,
        room_id.to_owned(),
        Arc::clone(&watching.slot),
    ));
    bridge.spawn(task, |_, _| {});
    watching.active = Some(Watcher {
        room_id: room_id.to_owned(),
        task: handle,
    });
}

#[allow(clippy::needless_pass_by_value)]
fn publish(watching: Res<PresenceWatch>, mut presence: ResMut<CallPresence>) {
    let reading = watching
        .slot
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(reading) = reading else { return };
    let current = watching.active.as_ref().map(|w| w.room_id.as_str());
    if current != Some(reading.room_id.as_str()) {
        return;
    }
    let next = CallPresence {
        room_id: Some(reading.room_id),
        people: reading.people,
    };
    if *presence != next {
        *presence = next;
    }
}
