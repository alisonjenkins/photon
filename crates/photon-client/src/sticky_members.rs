//! Call memberships that are sticky events (MSC4354, Matrix 2.0 calls).
//!
//! A client in this mode does not write its membership into the room's state. It sends an
//! `m.rtc.member` message that the homeserver keeps handing out until it lapses, at most an hour
//! later, and sends it again to stay. The SDK keeps the ones that stand for each room, decrypted.
//! A homeserver without sticky events hands out none, and then nothing here has anything to say.

use std::sync::Mutex;
use std::sync::PoisonError;

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk_base::sticky::StickyEvent;
use matrix_sdk_base::sticky::StickyEventsUpdate;
use matrix_sdk_base::sticky::StickyKey;
use photon_matrixrtc::membership::MEMBERSHIP_EVENT_TYPES;
use photon_matrixrtc::membership::says_left;
use serde_json::Value;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;

/// The sticky call memberships that stand in `room`, in the shape of a state event: the sticky
/// key is the `state_key`.
pub fn standing(room: &Room) -> Vec<Value> {
    let live = room.sticky_events().live();
    live.iter().filter_map(as_state).collect()
}

/// Who has a sticky call membership in `room`, one entry for each device.
pub fn people(room: &Room) -> Vec<OwnedUserId> {
    let live = room.sticky_events().live();
    live.into_iter()
        .filter(|event| as_state(event).is_some())
        .map(|event| event.key.sender)
        .collect()
}

fn is_membership(key: &StickyKey) -> bool {
    MEMBERSHIP_EVENT_TYPES.contains(&key.event_type.to_string().as_str())
}

/// `event` as a state event; `None` when it is no membership, or says that its device left.
fn as_state(event: &StickyEvent) -> Option<Value> {
    if !is_membership(&event.key) {
        return None;
    }
    let mut read: Value = serde_json::from_str(event.raw().json().get()).ok()?;
    if read.get("content").is_none_or(says_left) {
        return None;
    }
    let fields = read.as_object_mut()?;
    // The sender is the one the homeserver vouches for, whatever a decrypted event says.
    fields.insert("sender".to_owned(), event.key.sender.as_str().into());
    fields.insert("state_key".to_owned(), event.key.sticky_key.clone().into());
    Some(read)
}

/// The changes to the sticky events of one room, from the moment the room is known.
#[derive(Default)]
pub struct StickyWatch(Mutex<Option<Receiver<StickyEventsUpdate>>>);

impl StickyWatch {
    /// Follow `room` from now on, unless that is so already.
    pub fn follow(&self, room: &Room) {
        let mut updates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if updates.is_none() {
            *updates = Some(room.sticky_events().subscribe());
        }
    }

    /// Resolves once a call membership came, went or was sent again. Never, for a room that is
    /// not followed.
    pub async fn changed(&self) {
        // Taken out while it waits; dropping the wait puts it back.
        let mut updates = Waiting {
            watch: self,
            updates: self.take(),
        };
        let updates = updates.updates.as_mut();
        let Some(updates) = updates else {
            return std::future::pending().await;
        };
        if !call_changed(updates).await {
            std::future::pending::<()>().await;
        }
    }

    fn take(&self) -> Option<Receiver<StickyEventsUpdate>> {
        let mut updates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        updates.take()
    }
}

struct Waiting<'a> {
    watch: &'a StickyWatch,
    updates: Option<Receiver<StickyEventsUpdate>>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let updates = self.updates.take();
        *self.watch.0.lock().unwrap_or_else(PoisonError::into_inner) = updates;
    }
}

/// Resolves once `updates` say that a call membership came, went, lapsed or was sent again.
/// `false` when they can say no more.
pub async fn call_changed(updates: &mut Receiver<StickyEventsUpdate>) -> bool {
    loop {
        match updates.recv().await {
            Ok(update) if touches_a_call(&update) => return true,
            Ok(_) => {}
            // Some were missed, and one of them may have been a membership.
            Err(RecvError::Lagged(_)) => return true,
            Err(RecvError::Closed) => return false,
        }
    }
}

fn touches_a_call(update: &StickyEventsUpdate) -> bool {
    let came = update.added.iter().chain(&update.updated);
    came.map(|event| &event.key)
        .chain(update.removed.iter().map(|gone| &gone.key))
        .any(is_membership)
}
