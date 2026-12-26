//! Searching the messages the browser keeps.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::SearchPage;
use photon_client::SearchQuery;
use photon_core::client_port::SearchPort;

use super::*;

/// There is no index of the messages in a browser, so its methods stay as the trait has them.
impl SearchPort for WebClientPort {
    fn search_messages(
        &self,
        query: SearchQuery,
        skip: usize,
    ) -> BoxFuture<'static, Result<SearchPage, ClientPortError>> {
        self.forward("Searching messages", move |port| {
            port.search_messages(query, skip)
        })
    }
}
