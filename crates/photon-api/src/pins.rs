//! The messages pinned in the open room.
//!
//! A GUI follows the room it shows: each [`PinsApi::follow_pins`] future ends when what is
//! pinned was read or changed, so nothing polls. The core keeps the pins of one room at a time.

use std::sync::Arc;

use crate::EventId;
use crate::Observable;
use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TrustIssue;

/// What a pinned message that was deleted or could not be read says.
pub const UNREADABLE_PIN: &str = "This message can't be shown";

/// The messages pinned in a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedVm {
    pub room: RoomId,
    /// The newest pin first.
    pub messages: Arc<[PinnedRow]>,
    /// This account may pin and unpin messages in the room.
    pub may_pin: bool,
}

impl PinnedVm {
    /// Whether `event` is pinned.
    #[must_use]
    pub fn is_pinned(&self, event: &EventId) -> bool {
        self.messages.iter().any(|pinned| pinned.event == *event)
    }
}

/// One pinned message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedRow {
    pub event: EventId,
    /// Who wrote it; `None` when it can't be shown.
    pub sender: Option<Arc<str>>,
    /// Its first line, or [`UNREADABLE_PIN`].
    pub text: Arc<str>,
    /// Why it may not be from who it says, or was not private.
    pub trust: Option<TrustIssue>,
}

/// The pinned messages of the room on screen.
pub trait PinsApi: Sized {
    /// The pinned messages of the room last followed; `None` until they are read.
    fn pinned(&self) -> &Observable<Option<PinnedVm>>;

    /// Follow what is pinned in `room`, in place of any room followed before. The first future
    /// reads it, and each one after that waits for a change.
    ///
    /// Resolves `true` when there is news, and the GUI follows again; `false` when another room
    /// is followed or this one can no longer be read, and the GUI stops. `None` while `room` is
    /// already followed.
    fn follow_pins(&self, session: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<bool>>;

    /// Pin `event` of the room followed, or unpin it. The change arrives through
    /// [`Self::pinned`]. Resolves `false` when the homeserver did not take it.
    ///
    /// `None` when the account may not pin messages there.
    fn set_pinned(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
        pinned: bool,
    ) -> Option<BoxFuture<bool>>;
}
