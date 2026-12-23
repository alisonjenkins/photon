//! Drafts kept between launches.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::DraftsPort;

impl DraftsPort for RealPort {
    fn kept_drafts(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::kept_drafts(&signed_in)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Reading the kept drafts",
                    source: Box::new(error),
                })
        })
    }

    fn keep_drafts(
        &self,
        drafts: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::keep_drafts(&signed_in, drafts)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Keeping the drafts",
                    source: Box::new(error),
                })
        })
    }
}
