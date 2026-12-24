//! The JSON a message came as, for whoever wants to see how it is made.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What the card has to show.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum SourceState {
    #[default]
    Loading,
    /// Indented JSON, decrypted when the message came encrypted. Characters that show as nothing
    /// are written as escapes.
    Ready {
        /// The message as first sent.
        original: Arc<str>,
        /// Its newest edit, when it was edited.
        edit: Option<Arc<str>>,
    },
    /// It could not be read; the cause is in the core's log.
    Failed,
}

// What people write stays out of logs.
impl fmt::Debug for SourceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Loading => "Loading",
            Self::Ready { .. } => "Ready",
            Self::Failed => "Failed",
        })
    }
}

/// The open card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceVm {
    pub event: EventId,
    pub state: SourceState,
}

/// Seeing a message's source.
pub trait SourceApi: Sized {
    /// The open card; `None` while it is closed.
    fn source(&self) -> &Observable<Option<SourceVm>>;

    /// Open the card for `event` of the open room. The GUI runs the future; what it finds is in
    /// [`Self::source`]. `None`, with no card, when no room is open.
    fn open_source(&self, session: &Session<SignedIn>, event: &EventId) -> Option<BoxFuture<()>>;

    /// Close the card.
    fn close_source(&self);
}
