//! Packs of custom emoji and stickers.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::collections::BTreeSet;

use photon_client::OutgoingSticker;
use photon_client::PackId;
use photon_client::RawPack;

use super::*;
use crate::client_port::ImagePacksPort;
use crate::client_port::image_packs::OPERATION;
use crate::client_port::image_packs::STICKER;

impl ImagePacksPort for FakePort {
    fn image_packs(
        &self,
        rooms: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<RawPack>, ClientPortError>> {
        self.log_request("image_packs");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .image_packs(&rooms)
                .await
                .map_err(|error| map_error(OPERATION, error))
        })
    }

    fn send_sticker(
        &self,
        sticker: OutgoingSticker,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("send_sticker");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .send_sticker(&sticker)
                .await
                .map_err(|error| map_error(STICKER, error))
        })
    }

    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        self.log_request("used_packs");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .used_packs()
                .await
                .map_err(|error| map_error(OPERATION, error))
        })
    }
}
