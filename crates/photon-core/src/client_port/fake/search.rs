//! Searching the fake's timelines, those paging back has not revealed too.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::KeepBack;
use photon_client::SearchPage;
use photon_client::SearchQuery;

use super::*;
use crate::client_port::IndexState;
use crate::client_port::SearchPort;

/// What the fake says its index takes until it is cleared.
const INDEX_BYTES: u64 = 3_500_000;

impl SearchPort for FakePort {
    fn search_messages(
        &self,
        query: SearchQuery,
        skip: usize,
    ) -> BoxFuture<'static, Result<SearchPage, ClientPortError>> {
        self.log_request("search_messages");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .search_messages(&query, skip)
                .await
                .map_err(|error| map_error("Searching messages", error))
        })
    }

    fn index_messages(&self, keep: KeepBack) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request(match keep {
            KeepBack::Quarter => "index_messages quarter",
            KeepBack::Year => "index_messages year",
            KeepBack::Everything => "index_messages everything",
        });
        Box::pin(std::future::ready(Ok(())))
    }

    fn index_state(&self) -> BoxFuture<'static, Result<IndexState, ClientPortError>> {
        let cleared = self.index_cleared.load(std::sync::atomic::Ordering::Relaxed);
        Box::pin(std::future::ready(Ok(IndexState {
            bytes: if cleared { 0 } else { INDEX_BYTES },
            history_read: !cleared,
        })))
    }

    fn clear_index(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("clear_index");
        let cleared = Arc::clone(&self.index_cleared);
        Box::pin(async move {
            cleared.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        })
    }
}
