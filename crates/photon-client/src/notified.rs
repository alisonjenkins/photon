//! Which message a room last notified about.
//!
//! The room list says that a room has something new, not which message it was. [`Notified`]
//! hears every message the account's push rules notify about, open room or not, and keeps the
//! newest of each room, so a click on a notification can go to it. What it says is kept only for
//! the notification itself: until that is made, or for a few seconds.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedTimelineEvent;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::AnySyncMessageLikeEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::SyncMessageLikeEvent;
use matrix_sdk::ruma::events::room::encrypted::OriginalSyncRoomEncryptedEvent;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::html::HtmlSanitizerMode;
use matrix_sdk::ruma::html::RemoveReplyFallback;
use matrix_sdk::ruma::push::Action;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::time::Instant;
use matrix_sdk::sync::Notification;
use photon_platform::ui_wake;
use serde_json::Value;

use crate::timeline::ItemContent;
use crate::timeline::html_of;
use crate::timeline::map_message;
use crate::timeline::map_sticker;

/// The types of event that a room shows as a message.
pub const MESSAGE_TYPES: [&str; 5] = [
    "m.poll.start",
    "m.room.encrypted",
    "m.room.message",
    "m.sticker",
    "org.matrix.msc3381.poll.start",
];

/// How long to wait before each try to read a message whose key had not arrived.
const RETRY_READ_MS: [u64; 4] = [150, 350, 750, 1_000];

/// What a message says is of use to the notification about it, which comes within this time.
const SAID_LASTS: Duration = Duration::from_secs(5);

/// Who wrote a message that notifies, and what.
#[derive(Clone, PartialEq, Eq)]
pub struct NoticeSaid {
    /// The name they have in the room, or else their user id.
    pub by: String,
    pub content: ItemContent,
    /// The HTML of a text, notice or emote, which can hide part of it.
    pub formatted: Option<String>,
}

// What someone wrote stays out of logs.
impl fmt::Debug for NoticeSaid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoticeSaid").finish_non_exhaustive()
    }
}

/// What the message a notification is about says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Words {
    /// Nothing here keeps them.
    NotKept,
    /// The message has not been heard or read yet, or was told already.
    NotYet,
    Said(Box<NoticeSaid>),
}

/// The newest messages of one room, by event id, and what they say.
#[derive(Debug, Default)]
struct Newest {
    message: Option<String>,
    mention: Option<String>,
    message_said: Option<(Instant, NoticeSaid)>,
    mention_said: Option<(Instant, NoticeSaid)>,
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
                let rooms = Weak::clone(&rooms);
                async move { hear(&rooms, &notification, room).await }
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

    /// What the newest message of `room_id` says, or its newest mention when `mention` is set.
    /// Each is given once, for the notification about it.
    #[must_use]
    pub fn take_words(&self, room_id: &str, mention: bool) -> Words {
        let Ok(room_id) = <&matrix_sdk::ruma::RoomId>::try_from(room_id) else {
            return Words::NotYet;
        };
        let mut rooms = self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(newest) = rooms.get_mut(room_id) else {
            return Words::NotYet;
        };
        let kept = if mention {
            newest.mention_said.take()
        } else {
            newest.message_said.take()
        };
        if kept.is_some() {
            // One notification tells of all there was.
            newest.message_said = None;
            newest.mention_said = None;
        }
        drop(rooms);
        kept.filter(|(heard, _)| heard.elapsed() < SAID_LASTS)
            .map_or(Words::NotYet, |(_, said)| Words::Said(Box::new(said)))
    }
}

async fn hear(rooms: &Weak<Rooms>, notification: &Notification, room: Room) {
    let Some(kept) = rooms.upgrade() else {
        return;
    };
    // An invite's events are stripped: there is no message to go to.
    let RawAnySyncOrStrippedTimelineEvent::Sync(raw) = &notification.event else {
        return;
    };
    let Some(event) = raw.deserialize_as_unchecked::<Value>().ok() else {
        return;
    };
    let Some(message) = shown_as(&event).map(str::to_owned) else {
        return;
    };
    let mention = notification.actions.iter().any(Action::is_highlight);
    let said = said(raw, &room).await;
    let unread = said.is_none() && is_encrypted(&event);
    remember(&kept, room.room_id(), &message, mention, said);
    ui_wake::request();
    if unread {
        // Not awaited: sync waits for its handlers.
        let raw = raw.clone().cast_unchecked();
        matrix_sdk::executor::spawn(read_later(Weak::clone(rooms), raw, room, message));
    }
}

/// Keep `message` as the newest of its room, with what it says.
fn remember(
    rooms: &Rooms,
    room_id: &matrix_sdk::ruma::RoomId,
    message: &str,
    mention: bool,
    said: Option<NoticeSaid>,
) {
    let said = said.map(|said| (Instant::now(), said));
    let mut rooms = rooms.lock().unwrap_or_else(PoisonError::into_inner);
    let newest = rooms.entry(room_id.to_owned()).or_default();
    if mention {
        newest.mention = Some(message.to_owned());
        newest.mention_said.clone_from(&said);
    }
    newest.message = Some(message.to_owned());
    newest.message_said = said;
    drop(rooms);
}

/// Read `raw`, the message `message` of `room`, once its key arrives, unless a newer one came.
async fn read_later(
    rooms: Weak<Rooms>,
    raw: Raw<OriginalSyncRoomEncryptedEvent>,
    room: Room,
    message: String,
) {
    for wait in RETRY_READ_MS {
        matrix_sdk::sleep::sleep(Duration::from_millis(wait)).await;
        let Ok(event) = room.decrypt_event(&raw, None).await else {
            continue;
        };
        let Some(said) = said(event.raw(), &room).await else {
            return;
        };
        let Some(rooms) = rooms.upgrade() else {
            return;
        };
        let mention = event
            .push_actions()
            .is_some_and(|actions| actions.iter().any(Action::is_highlight));
        let mut kept = rooms.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(newest) = kept.get_mut(room.room_id())
            && newest.message.as_deref() == Some(message.as_str())
        {
            let said = Some((Instant::now(), said));
            if mention {
                newest.mention = Some(message);
                newest.mention_said.clone_from(&said);
            }
            newest.message_said = said;
        }
        drop(kept);
        ui_wake::request();
        return;
    }
}

fn is_encrypted(event: &Value) -> bool {
    event.get("type").and_then(Value::as_str) == Some("m.room.encrypted")
}

/// Who wrote the message `raw` of `room`, and what; `None` when it can't be read or is of a kind
/// that has no words here.
pub async fn said(raw: &Raw<AnySyncTimelineEvent>, room: &Room) -> Option<NoticeSaid> {
    let AnySyncTimelineEvent::MessageLike(event) = raw.deserialize().ok()? else {
        return None;
    };
    let (sender, content, formatted) = match event {
        AnySyncMessageLikeEvent::RoomMessage(SyncMessageLikeEvent::Original(message)) => {
            // An edit's own body is for clients that do not know edits.
            let mut msgtype = match message.content.relates_to {
                Some(Relation::Replacement(edit)) => edit.new_content.msgtype,
                _ => message.content.msgtype,
            };
            // What it answers, which some clients put in front of the answer.
            msgtype.sanitize(HtmlSanitizerMode::Compat, RemoveReplyFallback::Yes);
            (message.sender, map_message(&msgtype), html_of(&msgtype))
        }
        AnySyncMessageLikeEvent::Sticker(SyncMessageLikeEvent::Original(sticker)) => {
            (sticker.sender, map_sticker(&sticker.content), None)
        }
        _ => return None,
    };
    let member = room.get_member_no_sync(&sender).await.ok().flatten();
    Some(NoticeSaid {
        by: member.map_or_else(|| sender.to_string(), |member| member.name().to_owned()),
        content,
        formatted,
    })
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
