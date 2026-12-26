//! Packs of custom emoji and stickers.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::collections::BTreeSet;

use photon_client::OutgoingSticker;
use photon_client::PackId;
use photon_client::RawPack;
use photon_client::RoomPacks;
use photon_core::client_port::ImagePacksPort;

use super::*;

impl ImagePacksPort for WebClientPort {
    fn image_packs(
        &self,
        rooms: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<RawPack>, ClientPortError>> {
        self.forward("Reading custom emoji", move |port| port.image_packs(rooms))
    }

    fn send_sticker(
        &self,
        sticker: OutgoingSticker,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending the sticker", move |port| port.send_sticker(sticker))
    }

    fn use_pack(&self, id: PackId, on: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Keeping the packs you use", move |port| port.use_pack(id, on))
    }

    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        self.forward("Reading custom emoji", |port| port.used_packs())
    }

    fn room_packs(&self, room_id: String) -> BoxFuture<'static, Result<RoomPacks, ClientPortError>> {
        self.forward("Reading custom emoji", move |port| port.room_packs(room_id))
    }

    fn set_pack(
        &self,
        id: PackId,
        was: Option<String>,
        content: Option<String>,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.forward("Changing the pack", move |port| port.set_pack(id, was, content))
    }

    fn upload_emoji(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.forward("Changing the pack", move |port| port.upload_emoji(bytes))
    }
}
