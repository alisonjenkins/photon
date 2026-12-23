//! What an edited message said before.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// One version of a message.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageVersion {
    /// When it was written, with the day.
    pub when: Arc<str>,
    /// What it said; `None` when it could not be decrypted.
    pub text: Option<Arc<str>>,
}

// What people write stays out of logs.
impl fmt::Debug for MessageVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageVersion")
            .field("when", &self.when)
            .field("readable", &self.text.is_some())
            .finish()
    }
}

/// What the card has to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum EditsState {
    #[default]
    Loading,
    /// Every version, newest first; the last is the message as first sent.
    Ready(Arc<[MessageVersion]>),
    /// They could not be read; the cause is in the core's log.
    Failed,
}

/// The open card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditsVm {
    pub event: EventId,
    pub state: EditsState,
}

/// Seeing how a message was edited.
pub trait EditsApi: Sized {
    /// The open card; `None` while it is closed.
    fn edits(&self) -> &Observable<Option<EditsVm>>;

    /// Open the card for `event` of the open room. The GUI runs the future; what it finds is in
    /// [`Self::edits`]. `None`, with no card, when no room is open.
    fn open_edits(&self, session: &Session<SignedIn>, event: &EventId) -> Option<BoxFuture<()>>;

    /// Close the card.
    fn close_edits(&self);
}
