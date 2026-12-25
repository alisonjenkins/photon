//! Messages saved for later, across the account's rooms.
//!
//! The list goes with the account to each of its devices. Its messages are named there by their
//! ids only, so the homeserver does not learn what they say.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::EventId;
use crate::Observable;
use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TrustIssue;

/// What a saved message that was deleted, holds no words or could not be read says.
pub const UNREADABLE_SAVED: &str = "This message can't be shown";

/// The saved messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedVm {
    /// The list is on show.
    pub open: bool,
    /// The list is being read. What was read before stays on show.
    pub loading: bool,
    /// The last read of the list failed.
    pub failed: bool,
    /// What each saved message says, the newest saved first; `None` until read.
    pub rows: Option<Arc<[SavedRow]>>,
    /// Every saved message, known without opening the list.
    pub events: Arc<[EventId]>,
}

impl SavedVm {
    /// Whether `event` is saved.
    #[must_use]
    pub fn is_saved(&self, event: &EventId) -> bool {
        self.events.contains(event)
    }

    /// The line that says why the list has nothing more to show.
    #[must_use]
    pub fn status(&self) -> Option<&'static str> {
        if self.loading && self.rows.is_none() {
            return Some(tr!("Reading your saved messages…"));
        }
        if self.failed {
            return Some(tr!("Your saved messages could not be read."));
        }
        self.rows
            .as_ref()
            .is_some_and(|rows| rows.is_empty())
            .then_some(tr!("Nothing is saved. A message's menu has Save for later."))
    }
}

/// One saved message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRow {
    pub room: RoomId,
    pub event: EventId,
    /// "Ada in General"; the parts that are not known are left out.
    pub from: Arc<str>,
    /// Its first line, or [`UNREADABLE_SAVED`].
    pub text: Arc<str>,
    /// What to say of where it came from, if there is reason for doubt.
    pub trust: Option<TrustIssue>,
}

/// Why a message was not saved or taken off the list. `Display` is the line to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFailed {
    /// As many messages as fit are saved.
    Full { most: usize },
    /// The homeserver did not take the change.
    Refused,
}

impl fmt::Display for SaveFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full { most } => write!(
                f,
                "{}", tr!("You have {most} saved messages, which is all that fit. Remove one first.", most = most)
            ),
            Self::Refused => f.write_str(tr!("Your saved messages could not be changed.")),
        }
    }
}

/// Saving messages for later.
pub trait SavedApi: Sized {
    /// The saved messages, and whether their list is open.
    fn saved(&self) -> &Observable<SavedVm>;

    /// Read which messages are saved, for a menu to offer the right line. A GUI asks once
    /// someone signs in.
    fn read_saved(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Open the list, or read it again; it is published before and after the read.
    fn open_saved_list(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Close the list.
    fn close_saved_list(&self);

    /// Save `event` of `room` for later, or take it off the list. Two changes at once are made
    /// one after the other.
    fn set_saved(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        event: &EventId,
        saved: bool,
    ) -> BoxFuture<Result<(), SaveFailed>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_why_it_is_empty() {
        let mut vm = SavedVm {
            loading: true,
            ..SavedVm::default()
        };
        assert_eq!(vm.status(), Some("Reading your saved messages…"));
        vm.loading = false;
        vm.rows = Some(Arc::from([]));
        assert!(vm.status().is_some_and(|line| line.starts_with("Nothing is saved")));
        vm.failed = true;
        assert_eq!(vm.status(), Some("Your saved messages could not be read."));
    }
}
