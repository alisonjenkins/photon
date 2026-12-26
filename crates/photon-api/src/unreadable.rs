//! Messages that will not decrypt: what may open one, and asking again for its key.

use photon_text::tr;

use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What the user can do to read a message that will not decrypt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    /// Ask again for its key: [`UnreadableApi::ask_for_key`].
    AskForKey,
    /// Restore from the recovery key or verify this session, both on the encryption panel.
    OpenEncryption,
}

/// What came of asking for a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAnswer {
    /// The key is here, so the message is about to show.
    Found,
    /// The account's other sessions were asked, and may answer later.
    Asked,
    /// Nobody could be asked; the cause is in the core's log.
    Failed,
}

impl KeyAnswer {
    /// What to tell the user; `None` when the message itself says it all.
    #[must_use]
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Found => None,
            Self::Asked => Some(
                tr!("Your key backup does not have this message's key. Your other sessions were asked; the message opens if one of them sends it."),
            ),
            Self::Failed => Some(tr!("The key could not be asked for. The log has details.")),
        }
    }
}

/// Asking for the keys of messages that will not decrypt.
pub trait UnreadableApi: Sized {
    /// Ask again for the key of `event`, a message of the open room: first the key backup,
    /// then the account's other sessions. `None` when no room is open.
    fn ask_for_key(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
    ) -> Option<BoxFuture<KeyAnswer>>;
}
