//! The list of a room's threads, the one with the newest reply first.

use std::sync::Arc;

use crate::EventId;
use crate::Observable;
use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TrustIssue;

/// The open list of a room's threads.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact about the list, not a state"
)]
pub struct ThreadListVm {
    pub room: RoomId,
    /// Only the threads this account took part in are listed.
    pub mine: bool,
    pub threads: Arc<[ThreadRow]>,
    /// A page is on its way.
    pub loading: bool,
    /// The last page asked for could not be read; asking for more tries again.
    pub failed: bool,
    /// There are older threads to ask for.
    pub more: bool,
}

/// One thread of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRow {
    /// The message it starts from, which opens it.
    pub root: EventId,
    pub sender: Arc<str>,
    /// What the first message says, on one line.
    pub text: Arc<str>,
    /// How many replies it has, in words.
    pub replies: Arc<str>,
    /// Who wrote the newest reply and what it says, on one line.
    pub latest: Option<Arc<str>>,
    /// When something was last said in it.
    pub when: Arc<str>,
    /// Somebody answered in it since this account, which took part, last read it.
    pub unread: bool,
    /// Why the first message may not be from who it says, or was not private.
    pub trust: Option<TrustIssue>,
    /// The same of the newest reply.
    pub latest_trust: Option<TrustIssue>,
}

/// Listing a room's threads.
pub trait ThreadListApi: Sized {
    /// The open list; `None` while it is closed.
    fn thread_list(&self) -> &Observable<Option<ThreadListVm>>;

    /// List the threads of `room`, or with `mine` those this account took part in, in place of
    /// any open list. It opens at once; the GUI runs the future to fill it.
    fn list_threads(&self, session: &Session<SignedIn>, room: RoomId, mine: bool)
    -> BoxFuture<()>;

    /// Get the threads after the last one listed, or try the page that failed again. `None`
    /// when there are none, or while a page is on its way.
    fn more_threads(&self) -> Option<BoxFuture<()>>;

    /// Close the list.
    fn close_thread_list(&self);
}
