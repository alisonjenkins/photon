//! Rooms used as a forum: a list of posts, each with its answers in its thread (spec 021 B90).
//!
//! It is the room's own setting, so everyone in it with Photon sees the posts. Other Matrix
//! clients show the same messages and threads as in any room.

use std::sync::Arc;

use crate::EventId;
use crate::RoomId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TrustIssue;

/// The followed room as a forum.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent fact about the room, not a state"
)]
pub struct ForumVm {
    pub room: RoomId,
    /// The room is a forum; it is a chat otherwise, and has no posts.
    pub on: bool,
    /// This user may make it a forum, or a chat again.
    pub may_change: bool,
    /// The pinned ones first, then the one with the newest message.
    pub posts: Arc<[ForumPost]>,
    /// The tags the posts have, in alphabetical order.
    pub tags: Arc<[Arc<str>]>,
    /// Older posts are on their way.
    pub loading: bool,
    /// They could not be read; asking for more tries again.
    pub failed: bool,
    /// There are older posts with answers to ask for. Those nobody answered come with the
    /// room's older messages.
    pub more: bool,
    /// A change of what the room is, is with the homeserver.
    pub changing: bool,
    /// Why the last change was not made.
    pub failure: Option<RoomsFailure>,
}

/// One post: a message of the room, and what was said about it.
#[derive(Clone, PartialEq, Eq)]
pub struct ForumPost {
    /// The message, which opens the post's thread; `None` while it is on its way.
    pub root: Option<EventId>,
    pub sender: Arc<str>,
    /// Its first line, without its tags.
    pub title: Arc<str>,
    /// What it is about, written as `[Raid]` before the title. Each is spelled as
    /// [`ForumVm::tags`] has it.
    pub tags: Arc<[Arc<str>]>,
    /// How it goes on, on one line.
    pub text: Option<Arc<str>>,
    /// How many answers it has, in words.
    pub replies: Arc<str>,
    /// Who wrote the newest answer and what it says, on one line.
    pub latest: Option<Arc<str>>,
    /// When something was last said in it.
    pub when: Arc<str>,
    /// Somebody answered since this account, which took part, last read it.
    pub unread: bool,
    /// It is pinned in the room.
    pub pinned: bool,
    /// Why the post may not be from who it says, or was not private.
    pub trust: Option<TrustIssue>,
    /// The same of the newest answer.
    pub latest_trust: Option<TrustIssue>,
}

// Message text stays out of logs: a derived `Debug` would print it.
impl std::fmt::Debug for ForumPost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForumPost")
            .field("root", &self.root)
            .field("unread", &self.unread)
            .finish_non_exhaustive()
    }
}

/// What the core offers a GUI for a room used as a forum.
pub trait ForumApi: Sized {
    /// The followed room; `None` until it is read.
    fn forum(&self) -> &Observable<Option<ForumVm>>;

    /// Read whether `room`, the open one, is a forum, or wait for news of the posts it has.
    /// The future gives whether to follow on. `None` while `room` is followed already.
    fn follow_forum(&self, session: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<bool>>;

    /// Make the followed room a forum, or a chat again. `None` when this user may not, or a
    /// change is under way.
    fn set_forum(&self, session: &Session<SignedIn>, on: bool) -> Option<BoxFuture<()>>;

    /// Get the older posts that have answers, or try again. `None` when there are none, or
    /// while they are on their way.
    fn more_posts(&self) -> Option<BoxFuture<()>>;
}
