//! What an edited message said before.

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::IncludeRelations;
use matrix_sdk::room::RelationsOptions;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::uint;
use serde::Deserialize;

use crate::TimelineError;

/// How many times to ask for more edits, a hundred at a time: a message edited more often than
/// that shows its newest ones.
const PAGES: usize = 5;

/// One version of a message.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageVersion {
    /// When its sender says it was written, in milliseconds since the Unix epoch.
    pub timestamp_ms: u64,
    /// What it said; `None` when it could not be decrypted.
    pub body: Option<String>,
}

// What people write stays out of logs.
impl std::fmt::Debug for MessageVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageVersion")
            .field("timestamp_ms", &self.timestamp_ms)
            .field("readable", &self.body.is_some())
            .finish()
    }
}

/// The parts of an event that say who wrote what, and when.
#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    sender: String,
    #[serde(default)]
    origin_server_ts: u64,
    #[serde(default)]
    content: Content,
}

#[derive(Default, Deserialize)]
struct Content {
    body: Option<String>,
    #[serde(rename = "m.new_content")]
    new: Option<New>,
}

#[derive(Deserialize)]
struct New {
    body: Option<String>,
}

/// Every version of the message `event_id` of `room`, newest first. The homeserver is asked: it
/// has edits the timeline never saw.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn message_edits(
    room: &Room,
    event_id: &str,
) -> Result<Vec<MessageVersion>, TimelineError> {
    let event = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
        event_id: event_id.to_owned(),
        source,
    })?;
    let failed = |source| TimelineError::Edits {
        room_id: room.room_id().to_string(),
        event_id: event_id.to_owned(),
        source: Box::new(source),
    };
    let first = room.load_or_fetch_event(&event, None).await.map_err(failed)?;
    let mut edits = Vec::new();
    let mut from = None;
    for _ in 0..PAGES {
        let options = RelationsOptions {
            from,
            limit: Some(uint!(100)),
            include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement),
            ..RelationsOptions::default()
        };
        let page = room
            .relations(event.clone(), options)
            .await
            .map_err(failed)?;
        edits.extend(page.chunk);
        from = page.next_batch_token;
        if from.is_none() {
            break;
        }
    }
    Ok(versions(&first, &edits))
}

/// `first` and the `edits` that count, newest first: those by the message's own sender, and
/// encrypted if the message was, or a homeserver could put words in someone's mouth.
fn versions(first: &TimelineEvent, edits: &[TimelineEvent]) -> Vec<MessageVersion> {
    let Some(original) = read(first) else {
        return Vec::new();
    };
    let encrypted = original.kind == ENCRYPTED || first.encryption_info().is_some();
    let mut versions: Vec<_> = edits
        .iter()
        .filter_map(|edit| {
            let event = read(edit)?;
            let unread = event.kind == ENCRYPTED;
            let counts = event.sender == original.sender
                && (unread || event.kind == MESSAGE)
                && (!encrypted || unread || edit.encryption_info().is_some());
            let body = event.content.new.and_then(|new| new.body);
            (counts && (unread || body.is_some())).then_some(MessageVersion {
                timestamp_ms: event.origin_server_ts,
                body,
            })
        })
        .collect();
    versions.sort_by_key(|version| std::cmp::Reverse(version.timestamp_ms));
    versions.push(MessageVersion {
        timestamp_ms: original.origin_server_ts,
        body: original.content.body,
    });
    versions
}

const ENCRYPTED: &str = "m.room.encrypted";
const MESSAGE: &str = "m.room.message";

fn read(event: &TimelineEvent) -> Option<Event> {
    serde_json::from_str(event.raw().json().get()).ok()
}
