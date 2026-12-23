//! Refusing every invite (spec 021 S9).
//!
//! The choice is a switch on the privacy settings page. The homeserver keeps it and acts on it,
//! so changing it takes a request, which the core asks the GUI to run with
//! [`Event::BlockInvites`](crate::events::Event::BlockInvites).

use crate::session::{BoxFuture, Session, SignedIn};

/// What the core offers for refusing invites.
pub trait InviteBlockApi: Sized {
    /// Ask the homeserver whether invites are refused, and show it on the privacy page. For when
    /// someone signed in and as the settings open. The GUI must run the future.
    fn read_invite_block(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Refuse every invite, or take them again. The page says when it did not work. `None` while
    /// another change is with the homeserver.
    fn block_invites(&self, session: &Session<SignedIn>, block: bool) -> Option<BoxFuture<()>>;
}
