//! Reporting a message to whoever runs this account's homeserver.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// How the report stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReportState {
    #[default]
    NotAsked,
    Sending,
    /// The homeserver has it.
    Sent,
    /// It could not be sent; asking again tries again.
    Failed,
}

/// The open report card.
#[derive(Clone, PartialEq, Eq)]
pub struct ReportVm {
    pub event: EventId,
    /// Who wrote the message.
    pub sender: Arc<str>,
    /// What the message says, on one short line.
    pub preview: Arc<str>,
    /// The room is encrypted, so whoever gets the report cannot read the message.
    pub encrypted: bool,
    pub state: ReportState,
}

// Message text stays out of logs.
impl fmt::Debug for ReportVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReportVm")
            .field("event", &self.event)
            .field("encrypted", &self.encrypted)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Reporting a message.
pub trait ReportApi: Sized {
    /// The open card; `None` while it is closed.
    fn reporting(&self) -> &Observable<Option<ReportVm>>;

    /// Open the card for `event` of the open room. `false`, with no card, when it is not a
    /// message there that can be reported.
    fn open_report(&self, event: &EventId) -> bool;

    /// Report the card's message for `reason`, which may be blank. The GUI runs the future; how it
    /// stands is in [`Self::reporting`]. `None` while it is being sent, once it was, and with no
    /// card open.
    fn send_report(&self, session: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>>;

    /// Close the card. A report on its way still goes out.
    fn close_report(&self);
}
