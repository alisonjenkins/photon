//! The messages this account saved for later, across its rooms.
//!
//! The list is account data, so every device of the account has it. The homeserver can read
//! account data, so the list names messages by their ids only, never what they say.

use std::collections::BTreeMap;

use futures_util::future::join_all;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnyGlobalAccountDataEventContent;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

use crate::PinnedWords;
use crate::SignedIn;
use crate::pins::words;

mod reminders;

pub use reminders::DueReminders;
pub use reminders::KeptReminders;
pub use reminders::Reminder;
pub use reminders::reminders;
pub use reminders::set_reminder;
pub use reminders::take_reminders;

/// The type the list is kept under.
pub const SAVED_TYPE: &str = photon_types::extension_name!("saved_messages");

/// How many messages can be saved: account data has to fit in one event, and each costs about
/// 150 bytes of its 64 KB, or 200 with a reminder.
pub const MOST_SAVED: usize = 300;

/// How many are asked for at once.
const AT_ONCE: usize = 5;

/// Names one saved message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRef {
    pub room_id: String,
    pub event_id: String,
}

/// One saved message, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedMessage {
    pub id: SavedRef,
    /// `None` when this account is no longer in the room.
    pub room_name: Option<String>,
    /// `None` when it was deleted, holds no words or could not be read.
    pub said: Option<PinnedWords>,
}

/// Why the list was not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum SavedError {
    #[error("{MOST_SAVED} messages are saved already")]
    Full,
    #[error("the homeserver did not answer")]
    Request(#[source] matrix_sdk::Error),
    #[error("the list of saved messages does not read")]
    Unreadable(#[source] serde_json::Error),
}

/// The list as it is kept, the newest last. Fields this version does not know, from a newer
/// one on another device, are kept as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct List {
    #[serde(default)]
    messages: Vec<Entry>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    room_id: String,
    event_id: String,
    /// When to remind the user of it, in milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remind_at: Option<u64>,
    /// That was done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reminded: bool,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

/// Which messages are saved, the newest first.
///
/// # Errors
/// [`SavedError::Request`] when the homeserver refuses or cannot be reached, and
/// [`SavedError::Unreadable`] when what it keeps is not such a list.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.refs", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn saved_refs(signed_in: &SignedIn) -> Result<Vec<SavedRef>, SavedError> {
    Ok(fetch(signed_in).await?.refs())
}

/// The saved messages and what they say, the newest first.
///
/// # Errors
/// As for [`saved_refs`]. A message that cannot be read is in the list without its words.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.read", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn saved_messages(signed_in: &SignedIn) -> Result<Vec<SavedMessage>, SavedError> {
    let refs = fetch(signed_in).await?.refs();
    let mut messages = Vec::with_capacity(refs.len());
    for some in refs.chunks(AT_ONCE) {
        let read = some.iter().map(|id| read(signed_in, id.clone()));
        messages.extend(join_all(read).await);
    }
    Ok(messages)
}

/// Save the message `id` for later, or take it off the list; returns what is then saved, the
/// newest first.
///
/// # Errors
/// [`SavedError::Full`] with nothing changed; the rest as for [`saved_refs`]. Nothing is
/// changed when the list cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.set", skip_all, fields(session_id = %signed_in.session_id, saved))]
pub async fn set_saved(
    signed_in: &SignedIn,
    id: &SavedRef,
    saved: bool,
) -> Result<Vec<SavedRef>, SavedError> {
    // The homeserver's own copy: sync may not have brought the last change yet.
    let mut list = fetch(signed_in).await?;
    if list.set(id, saved)? {
        put(signed_in, &list).await?;
    }
    Ok(list.refs())
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn put(signed_in: &SignedIn, list: &List) -> Result<(), SavedError> {
    let content = Raw::new(list)
        .map_err(SavedError::Unreadable)?
        .cast_unchecked::<AnyGlobalAccountDataEventContent>();
    signed_in
        .client
        .account()
        .set_account_data_raw(kept_under(), content)
        .await
        .map_err(SavedError::Request)?;
    tracing::info!(saved = list.messages.len(), "changed what is saved");
    Ok(())
}

fn kept_under() -> GlobalAccountDataEventType {
    GlobalAccountDataEventType::from(SAVED_TYPE)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn fetch(signed_in: &SignedIn) -> Result<List, SavedError> {
    signed_in
        .client
        .account()
        .fetch_account_data(kept_under())
        .await
        .map_err(SavedError::Request)?
        .map(|list| list.deserialize_as_unchecked::<List>())
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(SavedError::Unreadable)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn read(signed_in: &SignedIn, id: SavedRef) -> SavedMessage {
    let room = RoomId::parse(&id.room_id)
        .ok()
        .and_then(|room| signed_in.client.get_room(&room));
    let (Some(room), Ok(event)) = (room, EventId::parse(&id.event_id)) else {
        return SavedMessage {
            id,
            room_name: None,
            said: None,
        };
    };
    SavedMessage {
        room_name: room.display_name().await.ok().map(|name| name.to_string()),
        said: words(signed_in, &room, &event).await,
        id,
    }
}

impl List {
    fn refs(&self) -> Vec<SavedRef> {
        let newest_first = self.messages.iter().rev();
        newest_first
            .map(|entry| SavedRef {
                room_id: entry.room_id.clone(),
                event_id: entry.event_id.clone(),
            })
            .collect()
    }

    /// Put `id` on the list or take it off; whether that changed it.
    fn set(&mut self, id: &SavedRef, saved: bool) -> Result<bool, SavedError> {
        let is_it =
            |entry: &Entry| entry.room_id == id.room_id && entry.event_id == id.event_id;
        if self.messages.iter().any(is_it) == saved {
            return Ok(false);
        }
        if !saved {
            self.messages.retain(|entry| !is_it(entry));
            return Ok(true);
        }
        if self.messages.len() >= MOST_SAVED {
            return Err(SavedError::Full);
        }
        self.messages.push(Entry {
            room_id: id.room_id.clone(),
            event_id: id.event_id.clone(),
            remind_at: None,
            reminded: false,
            other: BTreeMap::new(),
        });
        Ok(true)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use serde_json::json;

    use super::*;

    fn id(event: &str) -> SavedRef {
        SavedRef {
            room_id: "!room:example.org".to_owned(),
            event_id: event.to_owned(),
        }
    }

    #[test]
    fn a_full_list_refuses_one_more_and_still_lets_one_go() {
        let mut list = List::default();
        for at in 0..MOST_SAVED {
            assert!(list.set(&id(&format!("${at}")), true).expect("room for it"));
        }
        assert!(matches!(list.set(&id("$more"), true), Err(SavedError::Full)));
        assert!(!list.set(&id("$0"), true).expect("it is there already"));
        assert!(list.set(&id("$0"), false).expect("taken off"));
        assert!(list.set(&id("$more"), true).expect("room again"));
        assert_eq!(list.refs().first(), Some(&id("$more")));
    }

    #[test]
    fn what_a_newer_version_wrote_is_kept() {
        let kept = json!({
            "messages": [
                { "room_id": "!room:example.org", "event_id": "$1", "later": 5 },
            ],
            "version": 2,
        });
        let mut list: List = serde_json::from_value(kept).expect("a list");
        list.set(&id("$2"), true).expect("saved");
        assert_eq!(
            serde_json::to_value(&list).expect("JSON"),
            json!({
                "messages": [
                    { "room_id": "!room:example.org", "event_id": "$1", "later": 5 },
                    { "room_id": "!room:example.org", "event_id": "$2" },
                ],
                "version": 2,
            })
        );
    }
}
