//! Drafts kept between launches.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::DraftsPort;

impl DraftsPort for FakePort {
    fn kept_drafts(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .kept_drafts()
                .map_err(|error| map_error("Reading the kept drafts", error))
        })
    }

    fn keep_drafts(
        &self,
        drafts: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("keep_drafts");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .keep_drafts(drafts)
                .map_err(|error| map_error("Keeping the drafts", error))
        })
    }
}
