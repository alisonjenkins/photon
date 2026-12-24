//! What was said in a room, read back through its history for an export.

use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnySyncMessageLikeEvent;
use matrix_sdk::ruma::events::AnySyncMessageLikeEvent as MessageLike;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::SyncMessageLikeEvent;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::uint;

use crate::Decryption;
use crate::ItemContent;
use crate::Sender;
use crate::SignedIn;
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::timeline::map_message;
use crate::timeline::map_sticker;

/// One part of a room's history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatPart {
    /// Newest first. Joins, name changes and deleted messages are left out.
    pub events: Vec<ChatEvent>,
    /// When the latest event of the part was sent, whatever it was. Senders choose their own
    /// times, so one odd clock must not make a whole part look old.
    pub latest_ms: Option<u64>,
    /// Where the next part starts; `None` at the start of the room.
    pub next: Option<String>,
}

/// Something a person sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatEvent {
    pub event_id: String,
    pub sender: Sender,
    /// When its sender says it was sent, in milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    /// How it was sent. Tells nothing for [`Said::Unreadable`].
    pub decryption: Decryption,
    pub said: Said,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Message(ItemContent),
    /// The message `of` says this from now on.
    Edit { of: String, content: ItemContent },
    /// It could not be decrypted.
    Unreadable,
}

/// Why a room's history was not read.
#[derive(Debug, thiserror::Error)]
pub enum ChatHistoryError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the history of {room_id} could not be read")]
    Read {
        room_id: String,
        #[source]
        source: Box<matrix_sdk::Error>,
    },
}

/// The hundred events of `room_id` before `from`, or its newest.
///
/// # Errors
/// [`ChatHistoryError::UnknownRoom`] for a room this account does not know;
/// [`ChatHistoryError::Read`] when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.chat_history", skip_all, fields(session_id = %signed_in.session_id, room_id, first = from.is_none()))]
pub async fn chat_history(
    signed_in: &SignedIn,
    room_id: &str,
    from: Option<String>,
) -> Result<ChatPart, ChatHistoryError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| ChatHistoryError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let mut options = MessagesOptions::backward().from(from.as_deref());
    options.limit = uint!(100);
    let messages = room
        .messages(options)
        .await
        .map_err(|source| ChatHistoryError::Read {
            room_id: room_id.to_owned(),
            source: Box::new(source),
        })?;
    let mut part = ChatPart {
        next: messages.end,
        ..ChatPart::default()
    };
    let encrypted = is_encrypted(&room).await;
    // `None` for someone this account ignores.
    let mut people: HashMap<OwnedUserId, Option<Sender>> = HashMap::new();
    for event in &messages.chunk {
        let Ok(AnySyncTimelineEvent::MessageLike(sent)) = event.raw().deserialize() else {
            continue;
        };
        let at = sent.origin_server_ts().get().into();
        part.latest_ms = part.latest_ms.max(Some(at));
        let Some(said) = said(event, &sent) else {
            continue;
        };
        let user = sent.sender().to_owned();
        if !people.contains_key(&user) {
            let sender = sender(signed_in, &room, &user).await;
            people.insert(user.clone(), sender);
        }
        let Some(sender) = people.get(&user).cloned().flatten() else {
            continue;
        };
        part.events.push(ChatEvent {
            event_id: sent.event_id().to_string(),
            sender,
            timestamp_ms: at,
            decryption: sent_as(event, encrypted),
            said,
        });
    }
    Ok(part)
}

/// What `sent` says; `None` for what is not a message, and for a deleted one.
fn said(event: &TimelineEvent, sent: &AnySyncMessageLikeEvent) -> Option<Said> {
    if event.kind.is_utd() {
        return Some(Said::Unreadable);
    }
    match sent {
        MessageLike::RoomMessage(SyncMessageLikeEvent::Original(message)) => {
            if let Some(Relation::Replacement(edit)) = &message.content.relates_to {
                return Some(Said::Edit {
                    of: edit.event_id.to_string(),
                    content: map_message(&edit.new_content.msgtype),
                });
            }
            Some(Said::Message(map_message(&message.content.msgtype)))
        }
        MessageLike::Sticker(SyncMessageLikeEvent::Original(sticker)) => {
            Some(Said::Message(map_sticker(&sticker.content)))
        }
        _ => None,
    }
}

async fn sender(signed_in: &SignedIn, room: &Room, user: &OwnedUserId) -> Option<Sender> {
    if signed_in.client.is_user_ignored(user).await {
        return None;
    }
    let member = room.get_member_no_sync(user).await.ok().flatten();
    Some(Sender {
        user_id: user.to_string(),
        display_name: member
            .as_ref()
            .and_then(|member| member.display_name())
            .map(ToOwned::to_owned),
        avatar: None,
    })
}
