//! Watching who is in the call of a room, for the join hint.
//!
//! The Bevy-free half of the presence feed: the feed trait, the client-backed feed, and the
//! task that writes each change to a slot. The app owns the systems that start and stop it.

use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use futures_util::future::{AbortHandle, abortable};

use super::participants::{CallMemberSource, Joined, SyncParticipants};
use super::topic::topic_of;
use crate::client_port::ClientPort;
use crate::runtime::unix_now_ms;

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
    /// What the call is about, as someone in it wrote.
    pub topic: Option<String>,
}

pub type PresenceSlot = Arc<Mutex<Option<PresenceReading>>>;

/// Hears each new reading, from the watch task, after it was written to the slot.
pub type OnReading = Arc<dyn Fn(PresenceReading) + Send + Sync>;

/// Writes each change in `room_id`'s call to `slot`, and hands it to `on_reading`, until it
/// is aborted.
pub async fn watch(
    participants: RoomParticipants,
    room_id: String,
    slot: PresenceSlot,
    on_reading: OnReading,
) {
    let mut known = participants.next_joined(None).await;
    loop {
        let reading = PresenceReading {
            room_id: room_id.clone(),
            people: people(&known),
            topic: topic_of(&known, unix_now_ms()),
        };
        // Only a different reading is worth a frame.
        let changed = {
            let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = held.as_ref() != Some(&reading);
            if changed {
                *held = Some(reading.clone());
            }
            changed
        };
        if changed {
            on_reading(reading);
        }
        known = participants.next_joined(Some(&known)).await;
    }
}

/// Distinct people among `devices`. Decided overnight, review: a person with two devices in the
/// call counts once; the hint says "people", not "devices".
#[must_use]
pub fn people(devices: &[Joined]) -> usize {
    let mut users: Vec<&str> = devices.iter().map(|device| device.participant.user_id.as_str()).collect();
    users.sort_unstable();
    users.dedup();
    users.len()
}

/// The watch task of one room. Dropping it stops the task.
struct Active {
    room_id: String,
    task: AbortHandle,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Which room's call is watched, and the latest reading of it. One watch runs at a time: the
/// room a GUI says is wanted, switched, kept or stopped as that changes.
pub struct PresenceWatcher {
    feed: Arc<dyn PresenceFeed>,
    slot: PresenceSlot,
    active: Option<Active>,
    on_reading: OnReading,
}

impl PresenceWatcher {
    /// A watcher whose readings only wake the UI to read [`Self::reading`].
    #[must_use]
    pub fn new(feed: Arc<dyn PresenceFeed>) -> Self {
        Self::with_on_reading(
            feed,
            Arc::new(|_| photon_platform::ui_wake::request()),
        )
    }

    /// A watcher that hands each new reading to `on_reading`.
    #[must_use]
    pub fn with_on_reading(feed: Arc<dyn PresenceFeed>, on_reading: OnReading) -> Self {
        Self {
            feed,
            slot: PresenceSlot::default(),
            active: None,
            on_reading,
        }
    }

    /// Watch `wanted`, the room the GUI has open or is still opening (the call button shows
    /// while the room's messages load, so who is in the call is wanted by then too). The
    /// same room as before keeps its watch running, with no new read. Another room, or
    /// `None`, stops the old watch and drops its reading; `spawn` runs the new one.
    ///
    /// Returns true when the watch moved on, so the GUI drops the count it showed. A room
    /// that cannot be watched (no `spawn`, or the feed refuses) shows no count, and is tried
    /// again at the next call.
    #[tracing::instrument(name = "presence_watcher.follow", skip_all, fields(watching = wanted.is_some()))]
    pub fn follow(
        &mut self,
        wanted: Option<&str>,
        spawn: Option<&dyn Fn(BoxFuture<'static, ()>)>,
    ) -> bool {
        if self.active.as_ref().map(|active| active.room_id.as_str()) == wanted {
            return false;
        }
        // Dropping the old watch stops it.
        self.active = None;
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let Some(room_id) = wanted else { return true };
        let Some(spawn) = spawn else {
            tracing::warn!("not watching the room's call: nothing to run the watch on");
            return true;
        };
        let participants = match self.feed.watch(room_id) {
            Ok(participants) => participants,
            Err(error) => {
                tracing::warn!(%error, "not watching the room's call");
                return true;
            }
        };
        let (task, handle) = abortable(watch(
            participants,
            room_id.to_owned(),
            Arc::clone(&self.slot),
            Arc::clone(&self.on_reading),
        ));
        spawn(Box::pin(async move {
            let _ = task.await;
        }));
        self.active = Some(Active {
            room_id: room_id.to_owned(),
            task: handle,
        });
        true
    }

    /// The latest reading of the room being watched. A reading from a room switched away from
    /// is never returned.
    #[must_use]
    pub fn reading(&self) -> Option<PresenceReading> {
        let reading = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let current = self.active.as_ref().map(|active| active.room_id.as_str());
        (current == Some(reading.room_id.as_str())).then_some(reading)
    }
}
