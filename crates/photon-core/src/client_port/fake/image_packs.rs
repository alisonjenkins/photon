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

use super::*;
use crate::client_port::ImagePacksPort;
use crate::client_port::image_packs::CHANGE;
use crate::client_port::image_packs::OPERATION;
use crate::client_port::image_packs::STICKER;
use crate::client_port::image_packs::USE;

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
        let port = self.clone();
        Box::pin(async move {
            let failed = |error| map_error(STICKER, error);
            client.send_sticker(&sticker).await.map_err(failed)?;
            // The fake appends the echo to its own list; report it as the next diff.
            let room = &sticker.room_id;
            let items = client.open_timeline(room).await.map_err(failed)?;
            if let Some(root) = &sticker.thread_root {
                let replies = client.open_thread(room, root).await.map_err(failed)?;
                port.push_thread_reply(room, root, replies.last().cloned());
                port.push_root_change(room, root, &items);
            } else {
                push_own_echo(&port.open_rooms(), room, items.last().cloned());
            }
            Ok(())
        })
    }

    fn use_pack(&self, id: PackId, on: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("use_pack");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .use_pack(id, on)
                .await
                .map_err(|error| map_error(USE, error))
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

    fn room_packs(&self, room_id: String) -> BoxFuture<'static, Result<RoomPacks, ClientPortError>> {
        self.log_request("room_packs");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .room_packs(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))
        })
    }

    fn set_pack(
        &self,
        id: PackId,
        was: Option<String>,
        content: Option<String>,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.log_request("set_pack");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_pack(id, was, content)
                .await
                .map_err(|error| map_error(CHANGE, error))
        })
    }

    fn upload_emoji(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<String, ClientPortError>> {
        self.log_request("upload_emoji");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .upload_emoji(bytes)
                .await
                .map_err(|error| map_error(CHANGE, error))
        })
    }
}
