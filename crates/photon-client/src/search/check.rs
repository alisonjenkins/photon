//! What a message is checked for once it is read, whether an index named it or not.

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::events::room::message::{
    MessageType, OriginalSyncRoomMessageEvent, Relation, RoomMessageEventContentWithoutRelation,
    SyncRoomMessageEvent,
};
use matrix_sdk::ruma::events::{AnySyncMessageLikeEvent, AnySyncTimelineEvent, Mentions};
use matrix_sdk::ruma::{EventId, UserId};

use super::Holds;
use super::SearchQuery;
use crate::Sender;

/// The hits one page aims for. A page holds a few more when its last batch has several.
pub(super) const PAGE_HITS: usize = 20;

/// How many messages are read at once to check them.
pub(super) const BATCH: usize = 10;

/// The most messages read for one page. A rare filter over a long history gives a page with
/// few hits, and the rest on request, instead of a search without an end.
pub(super) const PAGE_READS: usize = 400;

/// What went wrong in the store. In a browser that is a value of the page's own thread.
#[cfg(not(target_arch = "wasm32"))]
pub(super) type StoreError = Box<dyn std::error::Error + Send + Sync>;
#[cfg(target_arch = "wasm32")]
pub(super) type StoreError = Box<dyn std::error::Error>;

/// Why a search gave nothing.
#[derive(Debug, thiserror::Error)]
pub enum SearchMessagesError {
    #[cfg(not(target_arch = "wasm32"))]
    #[error("the message index could not be read")]
    Index(#[source] matrix_sdk::message_search::SearchError),
    #[error("the direct messages could not be told from the other rooms")]
    DirectMessages(#[source] matrix_sdk::Error),
    #[error("the messages kept on this device could not be read")]
    Events(#[source] StoreError),
}

/// `user` by the name they set in `room`, as far as it is known here.
pub(super) async fn name_in(room: &Room, user: &UserId) -> Sender {
    let member = room.get_member_no_sync(user).await.ok().flatten();
    Sender {
        user_id: user.to_string(),
        display_name: member
            .as_ref()
            .and_then(|member| member.display_name())
            .map(ToOwned::to_owned),
        avatar: None,
    }
}

/// The message `event` is, unless it is something else, deleted or cannot be decrypted.
pub fn message_of(event: &TimelineEvent) -> Option<OriginalSyncRoomMessageEvent> {
    match event.raw().deserialize().ok()? {
        AnySyncTimelineEvent::MessageLike(AnySyncMessageLikeEvent::RoomMessage(
            SyncRoomMessageEvent::Original(message),
        )) => Some(message),
        _ => None,
    }
}

pub(super) fn thread_root(message: &OriginalSyncRoomMessageEvent) -> Option<&EventId> {
    match &message.content.relates_to {
        Some(Relation::Thread(thread)) => Some(&thread.event_id),
        _ => None,
    }
}

/// The filters the index knows nothing about. `content` is what the message says now.
pub(super) fn matches(
    query: &SearchQuery,
    original: &OriginalSyncRoomMessageEvent,
    content: &RoomMessageEventContentWithoutRelation,
) -> bool {
    (!query.in_thread || thread_root(original).is_some())
        && (query.mentions.is_empty() || mentions_any(content.mentions.as_ref(), &query.mentions))
        && query.has.iter().all(|&held| holds(&content.msgtype, held))
}

fn mentions_any(mentions: Option<&Mentions>, users: &[String]) -> bool {
    mentions.is_some_and(|mentions| {
        mentions.room
            || mentions
                .user_ids
                .iter()
                .any(|mentioned| users.iter().any(|user| user == mentioned.as_str()))
    })
}

fn holds(message: &MessageType, held: Holds) -> bool {
    match held {
        Holds::Link => {
            let body = message.body();
            body.contains("https://") || body.contains("http://")
        }
        Holds::File => matches!(
            message,
            MessageType::File(_)
                | MessageType::Image(_)
                | MessageType::Video(_)
                | MessageType::Audio(_)
        ),
        Holds::Image => matches!(message, MessageType::Image(_)),
        Holds::Video => matches!(message, MessageType::Video(_)),
        Holds::Audio => matches!(message, MessageType::Audio(_)),
    }
}
