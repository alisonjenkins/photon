//! Marking every room the list shows read at once (an extra of parity row R5).

use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// Where marking the listed rooms read stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkAllReadVm {
    /// The homeserver is being asked, one room after another.
    pub busy: bool,
    /// Why a room of the last run was not marked. The other rooms were.
    pub failure: Option<RoomsFailure>,
}

/// What the core offers for marking many rooms read.
pub trait MarkAllReadApi: Sized {
    /// Where the run stands. Whether there is anything to mark is
    /// [`NavVm::unread`](crate::navigation::NavVm::unread).
    fn mark_all_read(&self) -> &Observable<MarkAllReadVm>;

    /// Mark every unread room the list shows now read to its end: those of the entry and the
    /// filter shown. Invites stay. `None` while a run is going, or with nothing unread. The GUI
    /// must run the future.
    fn mark_listed_read(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;
}
