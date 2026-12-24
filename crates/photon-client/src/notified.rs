//! Which message a room last notified about.
//!
//! The room list says that a room has something new, not which message it was. [`Notified`]
//! hears every message the account's push rules notify about, open room or not, and keeps the
//! newest of each room, so a click on a notification can go to it. Ids only, never text.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::push::Action;
use matrix_sdk::sync::Notification;
use serde_json::Value;

/// The types of event that a room shows as a message.
pub const MESSAGE_TYPES: [&str; 5] = [
    "m.poll.start",
    "m.room.encrypted",
    "m.room.message",
    "m.sticker",
    "org.matrix.msc3381.poll.start",
];

/// The newest messages of one room, by event id.
#[derive(Debug, Default)]
struct Newest {
    message: Option<String>,
    mention: Option<String>,
}

type Rooms = Mutex<HashMap<OwnedRoomId, Newest>>;

/// The newest notifying message of each room of one session.
#[derive(Debug, Default)]
pub struct Notified {
    rooms: Arc<Rooms>,
}

impl Notified {
    /// Listen to every room of `client`. Start it before the first sync.
    pub async fn start(client: &matrix_sdk::Client) -> Self {
        let notified = Self::default();
        // The client keeps its handlers for good, so this one must not keep the rooms.
        let rooms: Weak<Rooms> = Arc::downgrade(&notified.rooms);
        client
            .register_notification_handler(move |notification, room, _| {
                if let Some(rooms) = rooms.upgrade() {
                    remember(&rooms, room.room_id().to_owned(), &notification);
                }
                std::future::ready(())
            })
            .await;
        notified
    }

    /// The newest message `room_id` notified about, or its newest mention when `mention` is
    /// set. `None` when there has been none since the session went live.
    #[must_use]
    pub fn message(&self, room_id: &str, mention: bool) -> Option<String> {
        let room_id = <&matrix_sdk::ruma::RoomId>::try_from(room_id).ok()?;
        self.rooms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(room_id)
            .and_then(|newest| {
                if mention {
                    newest.mention.clone()
                } else {
                    newest.message.clone()
                }
            })
    }
}

fn remember(rooms: &Rooms, room_id: OwnedRoomId, notification: &Notification) {
    // An invite's events are stripped: there is no message to go to.
    let RawAnySyncOrStrippedTimelineEvent::Sync(event) = &notification.event else {
        return;
    };
    let Some(message) = event
        .deserialize_as_unchecked::<Value>()
        .ok()
        .and_then(|event| shown_as(&event).map(str::to_owned))
    else {
        return;
    };
    let mention = notification.actions.iter().any(Action::is_highlight);
    let mut rooms = rooms.lock().unwrap_or_else(PoisonError::into_inner);
    let newest = rooms.entry(room_id).or_default();
    if mention {
        newest.mention = Some(message.clone());
    }
    newest.message = Some(message);
    drop(rooms);
}

/// The id of the message a room shows for `event`: the one it edits, or its own.
fn shown_as(event: &Value) -> Option<&str> {
    if !MESSAGE_TYPES.contains(&event.get("type")?.as_str()?) {
        return None;
    }
    let edited = event
        .pointer("/content/m.relates_to")
        .filter(|relation| relation.get("rel_type").and_then(Value::as_str) == Some("m.replace"))
        .and_then(|relation| relation.get("event_id"));
    edited.or_else(|| event.get("event_id"))?.as_str()
}
