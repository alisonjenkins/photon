//! Whether a message answers someone's.
//!
//! The index knows nothing of answers, and an app need not mark an answer as a mention, so this
//! looks up who wrote the message that is answered.

use matrix_sdk::Client;
use matrix_sdk::ruma::events::room::message::{OriginalSyncRoomMessageEvent, Relation};
use matrix_sdk::ruma::{EventId, OwnedUserId, RoomId};

use super::SearchQuery;
use super::reactions::events;

/// Whether `message` answers someone `query` asks for, or it asks for nobody. An answer to a
/// message that is not kept on this device does not count: whose it is cannot be told without
/// asking the server for each.
pub(super) async fn answers(
    client: &Client,
    query: &SearchQuery,
    room: &RoomId,
    message: &OriginalSyncRoomMessageEvent,
) -> bool {
    if query.replied_to.is_empty() {
        return true;
    }
    for answered in answered(message) {
        let Some(author) = author(client, room, answered).await else {
            continue;
        };
        if author != message.sender && query.replied_to.iter().any(|id| id == author.as_str()) {
            return true;
        }
    }
    false
}

/// The messages `message` answers: the one it replies to, and the one that started its thread.
fn answered(message: &OriginalSyncRoomMessageEvent) -> impl Iterator<Item = &EventId> {
    let (root, reply) = match &message.content.relates_to {
        Some(Relation::Reply(reply)) => (None, Some(&reply.in_reply_to)),
        // For apps without threads a message in one also names the message before it, which it
        // does not answer.
        Some(Relation::Thread(thread)) => (
            Some(&thread.event_id),
            thread.in_reply_to.as_ref().filter(|_| !thread.is_falling_back),
        ),
        _ => (None, None),
    };
    let reply = reply.map(|reply| &reply.event_id);
    reply.into_iter().chain(root).map(AsRef::as_ref)
}

/// Who sent `event_id`, also when it was deleted since or cannot be decrypted.
async fn author(client: &Client, room: &RoomId, event_id: &EventId) -> Option<OwnedUserId> {
    let found = match events(client).await {
        Ok(events) => events.find_event(room, event_id).await.ok()?,
        Err(error) => {
            tracing::debug!(%error, "an answered message could not be read");
            None
        }
    };
    found?.raw().get_field("sender").ok()?
}
