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
use photon_client::image_packs;
use photon_client::room_packs;
use photon_client::set_pack;
use photon_client::upload_emoji;
use photon_client::use_pack;
use photon_client::used_packs;

use super::*;
use crate::client_port::ImagePacksPort;
use crate::client_port::image_packs::CHANGE;
use crate::client_port::image_packs::OPERATION;
use crate::client_port::image_packs::STICKER;
use crate::client_port::image_packs::USE;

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

    fn send_sticker(
        &self,
        sticker: OutgoingSticker,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let (room, thread) = (&sticker.room_id, sticker.thread_root.as_deref());
            let sender = live_sender(inner.live().as_ref(), room, thread)?;
            sender
                .send_sticker(&sticker)
                .await
                .map_err(|error| map_timeline(STICKER, room, &error))
        })
    }

    fn use_pack(&self, id: PackId, on: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            use_pack(&signed_in, &id, on)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: USE,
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

    fn room_packs(&self, room_id: String) -> BoxFuture<'static, Result<RoomPacks, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_packs(&signed_in, &room_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: OPERATION,
                    source: cause(&error),
                })
        })
    }

    fn set_pack(
        &self,
        id: PackId,
        was: Option<String>,
        content: Option<String>,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_pack(&signed_in, &id, was.as_deref(), content.as_deref())
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: CHANGE,
                    source: cause(&error),
                })
        })
    }

    fn upload_emoji(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            upload_emoji(&signed_in, bytes)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: CHANGE,
                    source: cause(&error),
                })
        })
    }
}
