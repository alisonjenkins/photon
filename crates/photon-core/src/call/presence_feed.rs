//! Watching who is in the call of a room, for the join hint.
//!
//! The Bevy-free half of the presence feed: the feed trait, the client-backed feed, and the
//! task that writes each change to a slot. The app owns the systems that start and stop it.

use std::sync::{Arc, Mutex, PoisonError};

use elementium_platform::call_media::ParticipantId;

use super::participants::{CallMemberSource, SyncParticipants};
use crate::client_port::ClientPort;

/// The participants feed of one room, over any membership source.
pub type RoomParticipants = SyncParticipants<Box<dyn CallMemberSource>>;

/// Watches who is in the call of a room.
pub trait PresenceFeed: Send + Sync + 'static {
    /// The participants feed of `room_id`, this device left out.
    ///
    /// # Errors
    /// Why the room cannot be watched, such as no signed-in account.
    fn watch(&self, room_id: &str) -> Result<RoomParticipants, String>;
}

/// [`PresenceFeed`] over the signed-in client's synced room state.
#[derive(Clone)]
pub struct ClientPresence {
    port: Arc<dyn ClientPort + Send + Sync>,
}

impl std::fmt::Debug for ClientPresence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientPresence").finish_non_exhaustive()
    }
}

impl ClientPresence {
    #[must_use]
    pub fn new(port: Arc<dyn ClientPort + Send + Sync>) -> Self {
        Self { port }
    }
}

impl PresenceFeed for ClientPresence {
    fn watch(&self, room_id: &str) -> Result<RoomParticipants, String> {
        let account = self
            .port
            .call_account()
            .map_err(|error| error.to_string())?;
        Ok(SyncParticipants {
            source: Box::new(account.member_watch(room_id)),
            own: ParticipantId {
                user_id: account.user_id,
                device_id: account.device_id,
            },
        })
    }
}

/// One reading handed from the watch task to the GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresenceReading {
    pub room_id: String,
    pub people: usize,
}

pub type PresenceSlot = Arc<Mutex<Option<PresenceReading>>>;

/// Writes each change in `room_id`'s call to `slot`, until it is aborted.
pub async fn watch(participants: RoomParticipants, room_id: String, slot: PresenceSlot) {
    let mut known = participants.next(None).await;
    loop {
        let reading = PresenceReading {
            room_id: room_id.clone(),
            people: people(&known),
        };
        // Only a different reading is worth a frame.
        let changed = {
            let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = held.as_ref() != Some(&reading);
            if changed {
                *held = Some(reading);
            }
            changed
        };
        if changed {
            elementium_platform::ui_wake::request();
        }
        known = participants.next(Some(&known)).await;
    }
}

/// Distinct people among `devices`. Decided overnight, review: a person with two devices in the
/// call counts once; the hint says "people", not "devices".
#[must_use]
pub fn people(devices: &[ParticipantId]) -> usize {
    let mut users: Vec<&str> = devices.iter().map(|d| d.user_id.as_str()).collect();
    users.sort_unstable();
    users.dedup();
    users.len()
}
