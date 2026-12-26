//! Searching messages (spec 015 US11, spec 021 M11).
//!
//! A GUI opens the search with [`SearchApi::open_search`], hands every edit of its field to
//! [`SearchApi::type_search`], and draws what [`SearchApi::search`] publishes: the messages
//! that match, newest first, and what could be typed next. Choosing a message goes to it with
//! [`JumpApi::show_message`](crate::jump::JumpApi::show_message).
//!
//! The search runs on this device, over the messages it has read, so encrypted rooms are
//! searched too and nothing typed here is sent anywhere.

use std::sync::Arc;

use photon_text::tr;

use crate::ids::EventId;
use crate::ids::RoomId;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TrustIssue;

/// The text that asks for the user's mentions. The space ends the filter, so that a word can be
/// typed after it.
pub const MENTIONS_ME: &str = "mentions:me ";

/// The text that asks for the reactions to the user's messages.
pub const REACTIONS_TO_ME: &str = "reactions:me ";

/// The text that asks for the answers to the user's messages.
pub const REPLIES_TO_ME: &str = "replies:me ";

/// The open search.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SearchVm {
    /// The room [`SearchScope::Room`] means: the open one. `None` while no room is open, when
    /// every room is searched.
    pub room: Option<RoomId>,
    pub room_name: Option<Arc<str>>,
    pub scope: SearchScope,
    /// The text the results are for.
    pub text: Arc<str>,
    /// The messages that match, newest first. While searching, those of the last search.
    pub hits: Arc<[HitRow]>,
    /// There may be older ones; [`SearchApi::more_results`] gets them.
    pub more: bool,
    pub searching: bool,
    /// What went wrong, or which part of the text means nothing.
    pub problem: Option<Arc<str>>,
    /// What could be typed next, best first.
    pub suggestions: Arc<[Suggestion]>,
}

impl std::fmt::Debug for SearchVm {
    /// Names no text: neither what is looked for nor what was said belongs in a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchVm")
            .field("room", &self.room)
            .field("scope", &self.scope)
            .field("hits", &self.hits.len())
            .field("more", &self.more)
            .field("searching", &self.searching)
            .field("suggestions", &self.suggestions.len())
            .finish_non_exhaustive()
    }
}

impl SearchVm {
    /// The line over the results, or `None` when they or the problem speak for themselves.
    #[must_use]
    pub fn status(&self) -> Option<&'static str> {
        if self.searching {
            Some(tr!("Searching…"))
        } else if self.problem.is_some() || self.text.trim().is_empty() || !self.hits.is_empty() {
            None
        } else if self.more {
            Some(tr!("Nothing found in the newest messages."))
        } else {
            Some(tr!("Nothing found."))
        }
    }
}

/// Where to search, unless the text says it with `in:` or `is:dm`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchScope {
    /// The open room.
    #[default]
    Room,
    /// Every joined room.
    Everywhere,
}

/// One message that matched, or one reaction to it, ready to draw.
#[derive(Clone, PartialEq, Eq)]
pub struct HitRow {
    pub room: RoomId,
    pub event: EventId,
    pub room_name: Arc<str>,
    /// Who wrote the message, or who reacted to it.
    pub sender: Arc<str>,
    /// When the message or the reaction was sent, with the day.
    pub sent: Arc<str>,
    /// What `sender` reacted to the message with, when the row is a reaction.
    pub reaction: Option<Arc<str>>,
    /// It is a reply in a thread.
    pub in_thread: bool,
    /// Why the message may not be from who it says, or was not private.
    pub trust: Option<TrustIssue>,
    /// The part of the message around the first match, on one line.
    pub text: Arc<[HitText]>,
}

impl HitRow {
    /// The line that says who the row is about.
    #[must_use]
    pub fn who(&self) -> String {
        self.reaction.as_ref().map_or_else(
            || self.sender.to_string(),
            |reaction| tr!("{name} reacted with {reaction}", name = self.sender, reaction = reaction),
        )
    }
}

impl std::fmt::Debug for HitRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HitRow")
            .field("room", &self.room)
            .field("event", &self.event)
            .finish_non_exhaustive()
    }
}

/// A piece of a message that matched.
#[derive(Clone, PartialEq, Eq)]
pub struct HitText {
    pub text: Arc<str>,
    /// It is a word that was looked for, to light up.
    pub matched: bool,
}

/// Something the user may want to type next.
#[derive(Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What to list it as.
    pub label: Arc<str>,
    /// What it is or takes, such as "a person".
    pub hint: Arc<str>,
    /// The whole text of the search once it is chosen.
    pub text: Arc<str>,
}

/// What the core offers for searching messages.
pub trait SearchApi: Sized {
    /// The open search, or `None` while it is closed.
    fn search(&self) -> &Observable<Option<SearchVm>>;

    /// Open the search on the open room, or move the open search there. The future, when there
    /// is one, must be run by the GUI: it searches the new room for the text there is.
    fn open_search(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Open the search, or use the open one, on the messages of every room that mention the
    /// user. A reply to them counts as one.
    fn open_mentions(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Search for `text`, replacing the search before it. `None` when it asks for nothing.
    fn type_search(&self, session: &Session<SignedIn>, text: &str) -> Option<BoxFuture<()>>;

    /// Search `scope` for the text there is.
    fn search_in(&self, session: &Session<SignedIn>, scope: SearchScope) -> Option<BoxFuture<()>>;

    /// Get the results after the last one shown. `None` when there are none, or when they are
    /// on their way.
    fn more_results(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// The search was of use: offer its text again while the app runs. It is kept nowhere else.
    fn keep_search(&self);

    /// Close the search and forget its results.
    fn close_search(&self);

    /// Read older messages onto this device and into the search's index, once a day, when nothing
    /// else is going on. A GUI runs this once an account is signed in; it ends when signing out
    /// does, or when it is started again.
    fn index_messages(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Look up how big the search's index is, for its settings page. The settings are about to
    /// be on screen.
    fn read_search_index(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Delete the search's index from this device. Messages can still be read; they are found
    /// again once they are read into a new index.
    fn clear_search_index(&self, session: &Session<SignedIn>) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn searched(text: &str) -> SearchVm {
        SearchVm {
            text: Arc::from(text),
            ..SearchVm::default()
        }
    }

    #[test]
    fn the_status_tells_nothing_found_from_nothing_found_yet() {
        assert_eq!(searched(" ").status(), None);
        assert_eq!(searched("lunch").status(), Some("Nothing found."));
        let more = SearchVm {
            more: true,
            ..searched("lunch")
        };
        assert!(more.status().is_some_and(|line| line.contains("newest")));
        let searching = SearchVm {
            searching: true,
            ..searched("lunch")
        };
        assert_eq!(searching.status(), Some("Searching…"));
    }

    #[test]
    fn what_is_searched_for_is_not_printed() {
        assert!(!format!("{:?}", searched("secret")).contains("secret"));
    }
}
