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

use std::sync::Arc;

use bevy::prelude::*;
use elementium_platform::BoxFuture;

pub use photon_core::call::presence_feed::{
    ClientPresence, PresenceFeed, PresenceReading, PresenceSlot, PresenceWatcher, RoomParticipants,
    watch,
};

use super::presence::CallPresence;
use crate::client_bridge::RoomOpenState;
use crate::runtime::AsyncBridge;

#[derive(Resource)]
struct PresenceWatch(PresenceWatcher);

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
            .insert_resource(PresenceWatch(PresenceWatcher::new(Arc::clone(&self.feed))))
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
    let bridge = bridge.as_deref();
    let run = |task: BoxFuture<'static, ()>| {
        if let Some(bridge) = bridge {
            bridge.spawn(task, |(), _: &mut World| {});
        }
    };
    let run: &dyn Fn(BoxFuture<'static, ()>) = &run;
    let spawn = bridge.map(|_| run);
    if watching.0.follow(wanted, spawn) && *presence != CallPresence::default() {
        *presence = CallPresence::default();
    }
}

#[allow(clippy::needless_pass_by_value)]
fn publish(watching: Res<PresenceWatch>, mut presence: ResMut<CallPresence>) {
    let Some(reading) = watching.0.reading() else {
        return;
    };
    let next = CallPresence {
        room_id: Some(reading.room_id),
        people: reading.people,
    };
    if *presence != next {
        *presence = next;
    }
}
