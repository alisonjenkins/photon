//! The pictures and files sent in a room, listed newest first.
//!
//! They are read in parts, going back in the room's history: the homeserver is asked, so the
//! list goes further than the timeline has. What is sent while the list is open shows once it
//! is opened again.

use std::sync::Arc;

use crate::EventId;
use crate::Observable;
use crate::RoomId;
use crate::UserId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::Attachment;
use crate::timeline::TrustIssue;

/// The open list of a room's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomFilesVm {
    pub room: RoomId,
    /// Newest first.
    pub files: Arc<[RoomFile]>,
    pub state: RoomFilesState,
}

/// How far a list of files has been read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomFilesState {
    /// The next part is on its way.
    Reading,
    /// There is more to read.
    More,
    /// The room's history ends here.
    All,
    /// The next part could not be read. Asking again tries again.
    Failed,
}

/// One picture or file, and the message it came in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomFile {
    pub event: EventId,
    pub sender: Arc<str>,
    pub sender_id: UserId,
    /// The day and time it was sent.
    pub when: Arc<str>,
    pub attachment: Attachment,
    /// Why it may not be from who it says, or was not private.
    pub trust: Option<TrustIssue>,
}

/// The files of the open room.
pub trait RoomFilesApi: Sized {
    /// The open list; `None` while it is closed.
    fn room_files(&self) -> &Observable<Option<RoomFilesVm>>;

    /// Open the list of `room`'s files, in place of any other. The future reads the first part.
    #[must_use = "the list stays empty until the future runs"]
    fn open_room_files(&self, session: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()>;

    /// Read the next part of the open list. `None` while a part is being read, and when there
    /// is no more.
    fn more_room_files(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    fn close_room_files(&self);
}
