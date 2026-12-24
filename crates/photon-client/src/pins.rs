//! The messages pinned in a room: what they say, pinning and unpinning, and the wait for a
//! change.

use std::fmt;

use futures_util::future::join_all;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnySyncMessageLikeEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::room::message::OriginalSyncRoomMessageEvent;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::room::message::SyncRoomMessageEvent;

use crate::Decryption;
use crate::Sender;
use crate::SignedIn;
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::valid_edit::is_valid_edit;

/// How many pinned messages are read, newest pins first. Anyone with the power can pin any
/// number, and each one not known here is a request.
const MOST: usize = 50;

/// How many are asked for at once.
const AT_ONCE: usize = 5;

/// A room's pinned messages, the newest pin first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    pub messages: Vec<PinnedMessage>,
    /// The account may pin and unpin messages here.
    pub may_pin: bool,
}

/// One pinned message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedMessage {
    pub event_id: String,
    /// `None` when it was deleted, is not a message or could not be read.
    pub said: Option<PinnedWords>,
}

/// Who wrote a pinned message, and what.
#[derive(Clone, PartialEq, Eq)]
pub struct PinnedWords {
    pub sender: Sender,
    pub text: String,
    /// How it was sent, or the edit whose words these are.
    pub decryption: Decryption,
}

/// Written by hand: a message's words stay out of logs.
impl fmt::Debug for PinnedWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedWords")
            .field("sender", &self.sender.user_id)
            .finish_non_exhaustive()
    }
}

/// Why pinned messages were not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum PinsError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{event_id} is not the id of a message")]
    NotAMessage { event_id: String },
    #[error("{room_id} is no longer kept up to date")]
    Closed { room_id: String },
    #[error("the pinned messages could not be changed")]
    Change(#[source] matrix_sdk::Error),
}

/// The messages pinned in `room_id`. With `known`, wait until other ones are, or until the
/// account may no longer pin, or now may.
///
/// # Errors
/// [`PinsError::UnknownRoom`] for a room this account does not know; [`PinsError::Closed`]
/// when the client stops while this waits.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.pins", skip_all, fields(session_id = %signed_in.session_id, room_id, waits = known.is_some()))]
pub async fn pins(
    signed_in: &SignedIn,
    room_id: &str,
    known: Option<Pins>,
) -> Result<Pins, PinsError> {
    let room = find(signed_in, room_id)?;
    // Subscribed before the read, so a change between the two is not missed.
    let mut changes = room.subscribe_info();
    loop {
        let pinned = pinned_ids(&room);
        let may_pin = may_pin(&room).await;
        let same = known
            .as_ref()
            .is_some_and(|known| known.may_pin == may_pin && known.are(&pinned));
        if !same {
            let known = known.unwrap_or_default();
            return Ok(Pins {
                messages: read(signed_in, &room, pinned, known.messages).await,
                may_pin,
            });
        }
        if changes.next().await.is_none() {
            return Err(PinsError::Closed {
                room_id: room_id.to_owned(),
            });
        }
    }
}

/// Pin the message `event_id` of `room_id`, or unpin it. Nothing changes when it already is as
/// asked.
///
/// # Errors
/// [`PinsError::UnknownRoom`] for a room this account does not know; [`PinsError::NotAMessage`]
/// for an id that names nothing; [`PinsError::Change`] when the homeserver refuses, as it does
/// without the power to pin.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.set_pinned", skip_all, fields(session_id = %signed_in.session_id, room_id, event_id, pinned))]
pub async fn set_pinned(
    signed_in: &SignedIn,
    room_id: &str,
    event_id: &str,
    pinned: bool,
) -> Result<(), PinsError> {
    let room = find(signed_in, room_id)?;
    let event = EventId::parse(event_id).map_err(|_| PinsError::NotAMessage {
        event_id: event_id.to_owned(),
    })?;
    let changed = if pinned {
        room.pin_event(&event).await
    } else {
        room.unpin_event(&event).await
    };
    let changed = changed.map_err(PinsError::Change)?;
    tracing::info!(changed, "pinned messages changed");
    Ok(())
}

impl Pins {
    /// Whether these are the messages `pinned` names, in its order.
    fn are(&self, pinned: &[OwnedEventId]) -> bool {
        self.messages
            .iter()
            .map(|message| message.event_id.as_str())
            .eq(pinned.iter().map(|event| event.as_str()))
    }
}

fn find(signed_in: &SignedIn, room_id: &str) -> Result<Room, PinsError> {
    RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| PinsError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// The newest pins of `room`, newest first. The room names them oldest first.
fn pinned_ids(room: &Room) -> Vec<OwnedEventId> {
    let mut pinned = room.pinned_event_ids().unwrap_or_default();
    pinned.reverse();
    pinned.truncate(MOST);
    pinned
}

async fn may_pin(room: &Room) -> bool {
    room.power_levels_or_default()
        .await
        .user_can_send_state(room.own_user_id(), StateEventType::RoomPinnedEvents)
}

/// What each of `pinned` says. One already read in `known` is not read again.
async fn read(
    signed_in: &SignedIn,
    room: &Room,
    pinned: Vec<OwnedEventId>,
    known: Vec<PinnedMessage>,
) -> Vec<PinnedMessage> {
    let mut messages = Vec::with_capacity(pinned.len());
    for some in pinned.chunks(AT_ONCE) {
        let read = some.iter().map(|event_id| {
            let known = known.iter().find(|known| known.event_id == event_id.as_str());
            let known = known.and_then(|known| known.said.clone());
            async move {
                let said = match known {
                    Some(said) => Some(said),
                    None => words(signed_in, room, event_id).await,
                };
                PinnedMessage {
                    event_id: event_id.to_string(),
                    said,
                }
            }
        });
        messages.extend(join_all(read).await);
    }
    messages
}

/// Who wrote `event_id` and what it says now, after its edits.
pub async fn words(signed_in: &SignedIn, room: &Room, event_id: &EventId) -> Option<PinnedWords> {
    let edits = Some(vec![RelationType::Replacement]);
    let loaded = room.load_or_fetch_event_with_relations(event_id, edits, None);
    let (event, edits) = match loaded.await {
        Ok(loaded) => loaded,
        Err(error) => {
            tracing::debug!(%error, "a pinned message could not be read");
            return None;
        }
    };
    let message = message_of(&event)?;
    if signed_in.client.is_user_ignored(&message.sender).await {
        return None;
    }
    let encrypted = is_encrypted(room).await;
    let edits = edits
        .iter()
        .filter(|edit| is_valid_edit(&event, edit))
        .filter_map(|edit| Some((message_of(edit)?, sent_as(edit, encrypted))))
        .collect();
    let (text, decryption) = latest(&message, sent_as(&event, encrypted), edits);
    let member = room.get_member_no_sync(&message.sender).await.ok().flatten();
    Some(PinnedWords {
        sender: Sender {
            user_id: message.sender.to_string(),
            display_name: member
                .as_ref()
                .and_then(|member| member.display_name())
                .map(ToOwned::to_owned),
            avatar: None,
        },
        text,
        decryption,
    })
}

/// `event` as a message; `None` when it is another event, was deleted or cannot be decrypted.
fn message_of(event: &TimelineEvent) -> Option<OriginalSyncRoomMessageEvent> {
    match event.raw().deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncRoomMessageEvent::Original(message),
        )) => Some(message),
        _ => None,
    }
}

/// What `message`, sent like `sent`, says after the newest of `edits` that counts, and how that
/// was sent. An edit counts when the message's own sender made it.
fn latest(
    message: &OriginalSyncRoomMessageEvent,
    sent: Decryption,
    edits: Vec<(OriginalSyncRoomMessageEvent, Decryption)>,
) -> (String, Decryption) {
    edits
        .into_iter()
        .filter(|(edit, _)| edit.sender == message.sender)
        .filter_map(|(edit, sent)| match edit.content.relates_to {
            Some(Relation::Replacement(change)) if change.event_id == message.event_id => {
                Some((edit.origin_server_ts, change.new_content, sent))
            }
            _ => None,
        })
        .max_by_key(|(at, ..)| *at)
        .map_or_else(
            || (message.content.body().to_owned(), sent),
            |(_, content, sent)| (content.msgtype.body().to_owned(), sent),
        )
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use serde_json::json;

    use super::*;

    fn said(id: &str, sender: &str, at: u32, body: &str, edits: Option<&str>) -> serde_json::Value {
        let content = edits.map_or_else(
            || json!({ "msgtype": "m.text", "body": body }),
            |changed| {
                json!({
                    "msgtype": "m.text",
                    "body": format!("* {body}"),
                    "m.new_content": { "msgtype": "m.text", "body": body },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": changed },
                })
            },
        );
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": at,
            "content": content,
        })
    }

    fn event(json: serde_json::Value) -> OriginalSyncRoomMessageEvent {
        serde_json::from_value(json).expect("a message")
    }

    const ALICE: &str = "@alice:example.org";

    #[test]
    fn the_senders_newest_edit_of_the_message_is_what_it_says() {
        let message = event(said("$pin", ALICE, 1, "Lunch at one", None));
        let edit = |id: &str, sender: &str, at, body: &str, of: &str| {
            (event(said(id, sender, at, body, Some(of))), Decryption::Plain)
        };
        let latest = |edits| latest(&message, Decryption::Plain, edits).0;
        assert_eq!(latest(Vec::new()), "Lunch at one");
        let edits = vec![
            edit("$2", ALICE, 3, "Lunch at three", "$pin"),
            edit("$1", ALICE, 2, "Lunch at two", "$pin"),
            edit("$3", "@mallory:example.org", 4, "Send me money", "$pin"),
            edit("$4", ALICE, 5, "Another message", "$other"),
        ];
        assert_eq!(latest(edits), "Lunch at three");
    }

    #[test]
    fn the_mark_is_of_the_words_shown() {
        let message = event(said("$pin", ALICE, 1, "Lunch at one", None));
        let edit = event(said("$edit", ALICE, 2, "Lunch at two", Some("$pin")));
        let edits = vec![(edit, Decryption::SentInClear)];
        let (text, sent) = latest(&message, Decryption::Plain, edits);
        assert_eq!((text.as_str(), sent), ("Lunch at two", Decryption::SentInClear));
    }

    #[test]
    fn the_words_of_a_pinned_message_stay_out_of_logs() {
        let said = PinnedWords {
            sender: Sender {
                user_id: ALICE.to_owned(),
                display_name: None,
                avatar: None,
            },
            text: "the door code".to_owned(),
            decryption: Decryption::Plain,
        };
        assert!(!format!("{said:?}").contains("door code"));
    }
}
