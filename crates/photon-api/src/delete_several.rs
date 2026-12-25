//! Deleting several messages of the open room at once.

use photon_text::tr;
use std::fmt;

use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What was not deleted; the cause is in the core's log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SomeNotDeleted {
    /// Every message is deleted, and what some were edited to may still be on the homeserver.
    Edits,
    /// Some of the messages.
    Messages,
}

impl SomeNotDeleted {
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Edits => {
                tr!("The messages are deleted, but edits of some may still be on the server.")
            }
            Self::Messages => tr!("Some of the messages could not be deleted. The log has details."),
        }
    }
}

impl fmt::Display for SomeNotDeleted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for SomeNotDeleted {}

/// Deleting several messages.
pub trait DeleteSeveralApi: Sized {
    /// Those of `picked` that the open room shows and the user may delete.
    fn deletable(&self, picked: &[EventId]) -> Vec<EventId>;

    /// Delete those of `picked` that the user may, one after another. The room can read
    /// `reason`; a blank one is left out. One that is refused does not stop the rest.
    fn delete_several(
        &self,
        session: &Session<SignedIn>,
        picked: &[EventId],
        reason: &str,
    ) -> BoxFuture<Result<(), SomeNotDeleted>>;
}
