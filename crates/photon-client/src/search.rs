//! Searching the messages this device has read, encrypted rooms included.
//!
//! The server cannot search encrypted rooms, so the search runs over an index kept on this
//! device. The SDK fills it as messages arrive and are decrypted, and `index_history` fills in
//! about the last three months. The index lies in the store's directory, encrypted under the
//! store's passphrase, so signing out deletes it with the store.
//!
//! A browser has no room for that index: its library needs files and threads. There a search
//! reads the messages the browser keeps ([`search_kept`]), and does not reach further back.
//!
//! The index knows a message's words, sender and time. The other filters, such as "has a
//! file", are checked on the message itself, newest first.

use crate::Decryption;
use crate::Sender;

mod check;
#[cfg(not(target_arch = "wasm32"))]
mod index;
mod kept;
#[cfg(not(target_arch = "wasm32"))]
mod older;
mod reactions;
mod replies;
#[cfg(not(target_arch = "wasm32"))]
mod words;

#[cfg(not(target_arch = "wasm32"))]
pub use index::index_store;
#[cfg(not(target_arch = "wasm32"))]
pub use index::{
    ClearIndexError, IndexState, clear_index, index_history, index_state, search_messages,
};
pub use check::SearchMessagesError;
#[cfg(not(target_arch = "wasm32"))]
pub use check::message_of;
pub use kept::search_kept;
#[cfg(not(target_arch = "wasm32"))]
pub use older::read_older;
#[cfg(not(target_arch = "wasm32"))]
pub use words::index_query;

/// How far back messages are read onto this device, to read and search them without a server.
/// Shortest first.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum KeepBack {
    /// About three months, which the SDK reads by itself.
    #[default]
    Quarter,
    Year,
    /// To the start of every room, or as far back as the server goes.
    Everything,
}

impl KeepBack {
    pub const ALL: [Self; 3] = [Self::Quarter, Self::Year, Self::Everything];

    /// How old the oldest message wanted is; `None` for any age.
    #[must_use]
    pub const fn reach(self) -> Option<std::time::Duration> {
        match self {
            Self::Quarter => Some(std::time::Duration::from_hours(91 * 24)),
            Self::Year => Some(std::time::Duration::from_hours(365 * 24)),
            Self::Everything => None,
        }
    }

    /// The same word in every version, to keep in a file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Quarter => "quarter",
            Self::Year => "year",
            Self::Everything => "everything",
        }
    }
}

/// What to look for. Every part that is set must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub words: Vec<SearchWords>,
    pub scope: SearchScope,
    /// Sent by any of these user ids; empty for anyone.
    pub senders: Vec<String>,
    /// Mentions any of these user ids; empty for no such filter.
    pub mentions: Vec<String>,
    /// Look for reactions to messages these user ids sent, instead of for messages; empty for no
    /// such search. The senders and times are then those of the reactions.
    pub reacted_to: Vec<String>,
    /// Answers by others to messages these user ids sent, or in threads they started; empty for
    /// no such filter.
    pub replied_to: Vec<String>,
    /// Holds every one of these.
    pub has: Vec<Holds>,
    /// Only replies in threads.
    pub in_thread: bool,
    /// Sent at this time or later, in milliseconds since the Unix epoch.
    pub from_ms: Option<u64>,
    /// Sent before this time, in milliseconds since the Unix epoch.
    pub until_ms: Option<u64>,
}

/// Which rooms to search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SearchScope {
    /// Every joined room.
    #[default]
    Everywhere,
    /// Every joined direct message.
    DirectMessages,
    /// These rooms, by id. One this account is not in is skipped.
    Rooms(Vec<String>),
}

/// Something a message can hold besides words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Link,
    /// Any attached file, pictures, videos and sounds included.
    File,
    Image,
    Video,
    Audio,
}

/// A message that matched.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub room_id: String,
    pub event_id: String,
    /// The root of the thread it was sent in.
    pub thread_root: Option<String>,
    pub sender: Sender,
    pub sent_ms: u64,
    /// What it says now, with its edits: the text, the caption or the file's name.
    pub text: String,
    /// How it was sent, or the edit whose words these are.
    pub decryption: Decryption,
    /// The hit is this reaction to the message, by `sender` at `sent_ms`.
    pub reaction: Option<String>,
}

impl std::fmt::Debug for SearchHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchHit")
            .field("room_id", &self.room_id)
            .field("event_id", &self.event_id)
            .field("text", &"[redacted]")
            .finish_non_exhaustive()
    }
}

/// Some of the messages that matched, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    /// Pass this as `skip` for the messages after these; `None` when there are no more.
    pub next: Option<usize>,
}

/// Words that must stand together in the message, in this order.
#[derive(Clone, PartialEq, Eq)]
pub struct SearchWords {
    pub text: String,
    /// The last word may go on: "hel" finds "hello", as while it is still being typed.
    pub unfinished: bool,
}

impl std::fmt::Debug for SearchWords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchWords")
            .field("text", &"[redacted]")
            .field("unfinished", &self.unfinished)
            .finish()
    }
}

impl SearchWords {
    /// Whether `text` says these words, in any case.
    #[must_use]
    pub fn are_in(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        let wanted = self.text.to_lowercase();
        text.match_indices(&wanted).any(|(at, _)| {
            let edge = |letter: Option<char>| letter.is_none_or(|letter| !letter.is_alphanumeric());
            let before = text.get(..at).and_then(|text| text.chars().next_back());
            let after = text
                .get(at.saturating_add(wanted.len())..)
                .and_then(|text| text.chars().next());
            edge(before) && (self.unfinished || edge(after))
        })
    }
}
