//! Searching messages, and the index the search runs over.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::KeepBack;
use photon_client::SearchPage;
use photon_client::SearchQuery;
use photon_platform::BoxFuture;

use super::*;

/// How much the index of messages holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexState {
    /// What it takes on this device's disk, in bytes.
    pub bytes: u64,
    /// Older messages have been read into it, not only new ones.
    pub history_read: bool,
}

/// Searching messages, and the index the search runs over.
/// Part of [`ClientPort`].
pub trait SearchPort {
    /// The messages matching `query`, newest first, after the first `skip` the index gives;
    /// the page says what to skip for the next one.
    fn search_messages(
        &self,
        query: SearchQuery,
        skip: usize,
    ) -> BoxFuture<'static, Result<SearchPage, ClientPortError>> {
        let _ = (query, skip);
        unsupported("Searching messages")
    }

    /// Read messages as far back as `keep` onto this device and into the index once the session
    /// has settled, unless that was done not long ago. Ends when it is done, when the session
    /// ends or when it is asked for again.
    fn index_messages(&self, keep: KeepBack) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = keep;
        unsupported("Reading older messages")
    }

    /// How much the index holds.
    fn index_state(&self) -> BoxFuture<'static, Result<IndexState, ClientPortError>> {
        unsupported("Searching messages")
    }

    /// Delete the index.
    fn clear_index(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unsupported("Searching messages")
    }
}

fn unsupported<T>(operation: &'static str) -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async move { Err(ClientPortError::Unsupported { operation }) })
}

impl<T: SearchPort + ?Sized> SearchPort for std::sync::Arc<T> {
    fn search_messages(
        &self,
        query: SearchQuery,
        skip: usize,
    ) -> BoxFuture<'static, Result<SearchPage, ClientPortError>> {
        T::search_messages(self, query, skip)
    }

    fn index_messages(&self, keep: KeepBack) -> BoxFuture<'static, Result<(), ClientPortError>> {
        T::index_messages(self, keep)
    }

    fn index_state(&self) -> BoxFuture<'static, Result<IndexState, ClientPortError>> {
        T::index_state(self)
    }

    fn clear_index(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        T::clear_index(self)
    }
}
