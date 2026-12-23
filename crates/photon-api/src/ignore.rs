//! Ignoring people: not seeing what they write or their invites, on any device (spec 021 S9).

use std::sync::Arc;

use crate::UserId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
use crate::session::{BoxFuture, Session, SignedIn};

/// Who the account ignores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IgnoredVm {
    /// Sorted by id; `None` until the homeserver has said.
    pub people: Option<Arc<[UserId]>>,
    /// The person being ignored, or heard again, while the homeserver is asked.
    pub changing: Option<UserId>,
    /// Why the last read or change did not work.
    pub failure: Option<RoomsFailure>,
}

impl IgnoredVm {
    /// Whether `user` is ignored; `None` until the homeserver has said.
    #[must_use]
    pub fn ignores(&self, user: &UserId) -> Option<bool> {
        Some(self.people.as_ref()?.contains(user))
    }
}

/// What the core offers for ignoring people.
pub trait IgnoreApi: Sized {
    /// Who the account ignores, as last read or changed.
    fn ignored(&self) -> &Observable<IgnoredVm>;

    /// Ask the homeserver who is ignored. For when a surface that shows it opens; what is shown
    /// stays until the answer. The GUI must run the future.
    fn read_ignored(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Ignore `user`, or hear them again. `None` for the user themselves, and while another
    /// change is with the homeserver.
    fn set_ignored(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        ignored: bool,
    ) -> Option<BoxFuture<()>>;
}
