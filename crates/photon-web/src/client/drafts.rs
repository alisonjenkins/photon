//! Drafts kept between launches.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::DraftsPort;

impl DraftsPort for WebClientPort {
    fn kept_drafts(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        self.forward("Reading the kept drafts", |port| port.kept_drafts())
    }

    fn keep_drafts(
        &self,
        drafts: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Keeping the drafts", |port| port.keep_drafts(drafts))
    }
}
