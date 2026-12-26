//! Searching messages, over the index `photon-client` keeps in the store's directory, or in a
//! browser over the messages it keeps.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::SearchPort;

/// A browser has no index, so a search reads the messages it keeps. There is no index to fill,
/// measure or clear either.
#[cfg(target_arch = "wasm32")]
impl SearchPort for RealPort {
    fn search_messages(
        &self,
        query: photon_client::SearchQuery,
        skip: usize,
    ) -> BoxFuture<'static, Result<photon_client::SearchPage, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::search_kept(&signed_in, &query, skip)
                .await
                .map_err(|error| failed("Searching messages", &error))
        })
    }
}

fn failed(operation: &'static str, error: &(dyn std::error::Error + 'static)) -> ClientPortError {
    ClientPortError::Failed {
        operation,
        source: cause(error),
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use futures_util::future::AbortHandle;
    use futures_util::future::Abortable;
    use photon_client::KeepBack;
    use photon_client::SearchPage;
    use photon_client::SearchQuery;
    use photon_client::clear_index;
    use photon_client::index_history;
    use photon_client::index_state;
    use photon_client::read_older;
    use photon_client::search_messages;

    use super::*;
    use crate::client_port::IndexState;

    /// How long after signing in older messages are read: once the rooms are in and the first
    /// ones have been opened.
    const INDEX_AFTER: std::time::Duration = std::time::Duration::from_secs(90);

    impl SearchPort for RealPort {
        fn search_messages(
            &self,
            query: SearchQuery,
            skip: usize,
        ) -> BoxFuture<'static, Result<SearchPage, ClientPortError>> {
            let inner = Arc::clone(&self.inner);
            Box::pin(async move {
                let signed_in = inner.signed_in()?;
                search_messages(&signed_in, &query, skip)
                    .await
                    .map_err(|error| failed("Searching messages", &error))
            })
        }

        fn index_messages(
            &self,
            keep: KeepBack,
        ) -> BoxFuture<'static, Result<(), ClientPortError>> {
            let inner = Arc::clone(&self.inner);
            Box::pin(async move {
                let signed_in = inner.signed_in()?;
                let store = inner.places.current().store;
                let (handle, registration) = AbortHandle::new_pair();
                if let Some(live) = inner.live().as_mut() {
                    live.indexing = Some(StopsIndexing(handle));
                }
                // Stopped when the session ends, so that it does not hold the client open.
                let reading = async {
                    crate::runtime::sleep(INDEX_AFTER).await;
                    index_history(&signed_in, &store).await;
                    read_older(&signed_in, &store, keep, |room| {
                        let live = inner.live();
                        let live_one = live.as_ref();
                        let is_open = live_one
                            .is_some_and(|live| live.timelines_of(room.as_str()).next().is_some());
                        drop(live);
                        is_open
                    })
                    .await;
                };
                let _ = Abortable::new(reading, registration).await;
                Ok(())
            })
        }

        fn index_state(&self) -> BoxFuture<'static, Result<IndexState, ClientPortError>> {
            let inner = Arc::clone(&self.inner);
            Box::pin(async move {
                let read = move || index_state(&inner.places.current().store);
                let state = tokio::task::spawn_blocking(read)
                    .await
                    .map_err(|error| failed("Reading the size of the search index", &error))?;
                Ok(IndexState {
                    bytes: state.bytes,
                    history_read: state.history_read,
                })
            })
        }

        fn clear_index(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
            let inner = Arc::clone(&self.inner);
            Box::pin(async move {
                let signed_in = inner.signed_in()?;
                clear_index(&signed_in, &inner.places.current().store)
                    .await
                    .map_err(|error| failed("Clearing the search index", &error))
            })
        }
    }
}

/// Stops reading older messages into the index when dropped, with the session.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct StopsIndexing(futures_util::future::AbortHandle);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for StopsIndexing {
    fn drop(&mut self) {
        self.0.abort();
    }
}
