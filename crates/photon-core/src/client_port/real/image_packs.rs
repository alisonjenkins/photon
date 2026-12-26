//! Packs of custom emoji and stickers.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::collections::BTreeSet;

use photon_client::PackId;
use photon_client::RawPack;
use photon_client::image_packs;
use photon_client::used_packs;

use super::*;
use crate::client_port::ImagePacksPort;
use crate::client_port::image_packs::OPERATION;

impl ImagePacksPort for RealPort {
    fn image_packs(
        &self,
        rooms: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<RawPack>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            image_packs(&signed_in, &rooms)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: OPERATION,
                    source: cause(&error),
                })
        })
    }

    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            used_packs(&signed_in)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: OPERATION,
                    source: cause(&error),
                })
        })
    }
}
