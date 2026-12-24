//! Deleting a message with everything it said.
//!
//! An edit is an event of its own, which the homeserver keeps when the message it changes is
//! deleted. So deleting only the message leaves the newer words on the homeserver, for every
//! member's client to ask for.

use std::time::Duration;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::IncludeRelations;
use matrix_sdk::room::RelationsOptions;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::uint;
use matrix_sdk::timeout::timeout;

/// How many times to ask for more edits, a hundred at a time.
const PAGES: usize = 10;

/// How long deleting waits to hear of edits: without a connection the message is still to go
/// from the timeline at once.
const PATIENCE: Duration = Duration::from_secs(5);

/// The edits that the sender of a message made to it.
pub struct Edits {
    ids: Vec<OwnedEventId>,
    /// The homeserver listed them. Otherwise these are the ones seen here.
    pub all: bool,
}

impl Edits {
    /// The edits that `sender` made to `message`. An event of anyone else that claims to be an
    /// edit of it changes nothing, and is theirs to delete.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    pub async fn of(room: &Room, message: &EventId, sender: &UserId) -> Self {
        let listed = timeout(listed(room, message), PATIENCE).await;
        let (events, all) = match listed {
            Ok(Ok(events)) => (events, true),
            Ok(Err(error)) => {
                tracing::warn!(%error, "the homeserver did not list a message's edits");
                (seen(room, message).await, false)
            }
            Err(error) => {
                tracing::warn!(%error, "the homeserver did not list a message's edits in time");
                (seen(room, message).await, false)
            }
        };
        let ids = events.iter().filter_map(|edit| {
            let by: OwnedUserId = edit.raw().get_field("sender").ok()??;
            let id = edit.event_id().filter(|_| by == sender)?;
            Some(id.to_owned())
        });
        Self {
            ids: ids.collect(),
            all,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Delete them, for the `reason` their message was. They go out like messages do: also
    /// after a time without a connection. `false` when one of them cannot be sent.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    pub async fn delete(self, room: &Room, reason: Option<&str>) -> bool {
        let mut sent = true;
        for edit in self.ids {
            if let Err(error) = room.send_queue().redact(edit, reason).await {
                tracing::warn!(%error, "an edit of a deleted message is not deleted");
                sent = false;
            }
        }
        sent
    }
}

/// The edits of `message` that the homeserver has.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn listed(room: &Room, message: &EventId) -> matrix_sdk::Result<Vec<TimelineEvent>> {
    let mut edits = Vec::new();
    let mut from = None;
    for _ in 0..PAGES {
        let options = RelationsOptions {
            from,
            limit: Some(uint!(100)),
            include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement),
            ..RelationsOptions::default()
        };
        let page = room.relations(message.to_owned(), options).await?;
        edits.extend(page.chunk);
        from = page.next_batch_token;
        if from.is_none() {
            break;
        }
    }
    Ok(edits)
}

/// The edits of `message` that were seen here.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn seen(room: &Room, message: &EventId) -> Vec<TimelineEvent> {
    let edits = vec![RelationType::Replacement];
    let client = room.client();
    let Some(events) = client.event_cache() else {
        return Vec::new();
    };
    let found = match events.room(room.room_id()).await {
        Ok((cache, _drop)) => cache.find_event_relations(message, Some(edits)).await,
        Err(error) => Err(error),
    };
    found.unwrap_or_else(|error| {
        tracing::warn!(%error, "a message's edits are not known here either");
        Vec::new()
    })
}
