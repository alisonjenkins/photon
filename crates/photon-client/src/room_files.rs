//! The pictures and files sent in a room, read back through its history.

use matrix_sdk::EncryptionState;
use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::filter::UrlFilter;
use matrix_sdk::ruma::events::AnySyncMessageLikeEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::room::message::SyncRoomMessageEvent;
use matrix_sdk::ruma::uint;

use crate::Decryption;
use crate::ItemContent;
use crate::Sender;
use crate::SignedIn;
use crate::origin::is_encrypted;
use crate::origin::sent_as;
use crate::timeline::map_message;

/// How many files one part has before reading stops.
const ENOUGH: usize = 30;

/// How many times one part asks for a hundred older events. In an encrypted room only this
/// client can tell which of them are files.
const REQUESTS: usize = 10;

/// One part of a room's files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomFilesPart {
    /// Newest first.
    pub files: Vec<SentFile>,
    /// Where the next part starts; `None` at the start of the room.
    pub next: Option<String>,
}

/// One picture or file, and the message it came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    pub event_id: String,
    pub sender: Sender,
    /// When its sender says it was sent, in milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    /// A picture, a video, a song, a voice message or another file.
    pub content: ItemContent,
    pub decryption: Decryption,
}

/// Whether the list of files has a message that says `content`. A sticker is no file.
#[must_use]
pub const fn is_file(content: &ItemContent) -> bool {
    matches!(
        content,
        ItemContent::Audio { .. }
            | ItemContent::Image { .. }
            | ItemContent::Video { .. }
            | ItemContent::Voice { .. }
            | ItemContent::File { .. }
    )
}

/// Why a room's files were not read.
#[derive(Debug, thiserror::Error)]
pub enum RoomFilesError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the history of {room_id} could not be read")]
    Read {
        room_id: String,
        #[source]
        source: Box<matrix_sdk::Error>,
    },
}

/// The files of `room_id` sent before `from`, or its newest ones.
///
/// # Errors
/// [`RoomFilesError::UnknownRoom`] for a room this account does not know;
/// [`RoomFilesError::Read`] when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.files", skip_all, fields(session_id = %signed_in.session_id, room_id, first = from.is_none()))]
pub async fn room_files(
    signed_in: &SignedIn,
    room_id: &str,
    from: Option<String>,
) -> Result<RoomFilesPart, RoomFilesError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| RoomFilesError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let encrypted = is_encrypted(&room).await;
    let mut part = RoomFilesPart {
        files: Vec::new(),
        next: from,
    };
    for _ in 0..REQUESTS {
        let mut options = MessagesOptions::backward().from(part.next.as_deref());
        options.limit = uint!(100);
        // Where that is not known, the filter could hide every file.
        if matches!(room.encryption_state(), EncryptionState::NotEncrypted) {
            options.filter.url_filter = Some(UrlFilter::EventsWithUrl);
        }
        let messages = room
            .messages(options)
            .await
            .map_err(|source| RoomFilesError::Read {
                room_id: room_id.to_owned(),
                source: Box::new(source),
            })?;
        for event in &messages.chunk {
            part.files.extend(sent_file(signed_in, &room, encrypted, event).await);
        }
        part.next = messages.end;
        if part.next.is_none() || part.files.len() >= ENOUGH {
            break;
        }
    }
    tracing::debug!(files = part.files.len(), more = part.next.is_some(), "files read");
    Ok(part)
}

/// The picture or file that came with the message `event_id` of `room_id`; `None` when it has
/// none, was deleted, or this user ignores its sender.
///
/// # Errors
/// As [`room_files`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.file", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn file_of(
    signed_in: &SignedIn,
    room_id: &str,
    event_id: &str,
) -> Result<Option<SentFile>, RoomFilesError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| RoomFilesError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    let Ok(event_id) = EventId::parse(event_id) else {
        return Ok(None);
    };
    let event = room
        .load_or_fetch_event(&event_id, None)
        .await
        .map_err(|source| RoomFilesError::Read {
            room_id: room_id.to_owned(),
            source: Box::new(source),
        })?;
    Ok(sent_file(signed_in, &room, is_encrypted(&room).await, &event).await)
}

/// The picture or file in `event`, if it is a message with one.
async fn sent_file(
    signed_in: &SignedIn,
    room: &Room,
    encrypted: bool,
    event: &TimelineEvent,
) -> Option<SentFile> {
    let AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
        SyncRoomMessageEvent::Original(message),
    )) = event.raw().deserialize().ok()?
    else {
        return None;
    };
    // An edit of a caption carries the file again.
    if matches!(message.content.relates_to, Some(Relation::Replacement(_))) {
        return None;
    }
    let content = map_message(&message.content.msgtype);
    if !is_file(&content)
        || signed_in.client.is_user_ignored(&message.sender).await
    {
        return None;
    }
    let member = room.get_member_no_sync(&message.sender).await.ok().flatten();
    Some(SentFile {
        event_id: message.event_id.to_string(),
        sender: Sender {
            user_id: message.sender.to_string(),
            display_name: member
                .as_ref()
                .and_then(|member| member.display_name())
                .map(ToOwned::to_owned),
            avatar: None,
        },
        timestamp_ms: message.origin_server_ts.get().into(),
        content,
        decryption: sent_as(event, encrypted),
    })
}
