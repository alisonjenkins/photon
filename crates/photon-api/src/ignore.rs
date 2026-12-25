//! Ignoring people: not seeing what they write or their invites, on any device (spec 021 S9).

use std::sync::Arc;

use crate::UserId;
use crate::observable::Observable;
use crate::rooms::RoomsFailure;
#[cfg(doc)]
use crate::rooms::RoomsVm;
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

    /// Ignore `user` and turn down every invite of theirs that waits for an answer, reported
    /// through [`Self::ignored`] and [`RoomsVm::invite`]. They are ignored first, so that a
    /// failure there leaves the invites to try again from. One invite that can't be turned down
    /// doesn't keep the others. Fails as busy while an invite is being answered or
    /// another change of who is ignored is going.
    fn refuse_invites_from(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
    ) -> BoxFuture<Result<(), RoomsFailure>>;
}
