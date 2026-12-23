//! Messages saved for later.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::SavedMessage;
use photon_client::SavedRef;
use photon_platform::BoxFuture;

use super::*;

/// Messages saved for later.
/// Part of [`ClientPort`].
pub trait SavedPort {
    /// Which messages are saved, the newest first.
    fn saved_refs(&self) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        unsupported("Reading the saved messages")
    }

    /// The saved messages and what they say, the newest first.
    fn saved_messages(&self) -> BoxFuture<'static, Result<Vec<SavedMessage>, ClientPortError>> {
        unsupported("Reading the saved messages")
    }

    /// Save the message `id`, or take it off the list; returns what is then saved.
    fn set_saved(
        &self,
        id: SavedRef,
        saved: bool,
    ) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        let _ = (id, saved);
        unsupported("Saving a message")
    }
}

fn unsupported<T>(operation: &'static str) -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async move { Err(ClientPortError::Unsupported { operation }) })
}

impl<T: SavedPort + ?Sized> SavedPort for std::sync::Arc<T> {
    fn saved_refs(&self) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        T::saved_refs(self)
    }

    fn saved_messages(&self) -> BoxFuture<'static, Result<Vec<SavedMessage>, ClientPortError>> {
        T::saved_messages(self)
    }

    fn set_saved(
        &self,
        id: SavedRef,
        saved: bool,
    ) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        T::set_saved(self, id, saved)
    }
}
