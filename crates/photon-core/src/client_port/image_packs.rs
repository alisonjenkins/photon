//! Packs of custom emoji and stickers.

use std::collections::BTreeSet;

use photon_client::OutgoingSticker;
use photon_client::PackId;
use photon_client::RawPack;
use photon_client::RoomPacks;
use photon_platform::BoxFuture;

use super::ClientPortError;

/// What a failed request was doing, for the words on screen.
pub(super) const OPERATION: &str = "Reading custom emoji";
pub(super) const STICKER: &str = "Sending the sticker";
pub(super) const CHANGE: &str = "Changing the pack";
pub(super) const USE: &str = "Keeping the packs you use";

/// Packs of custom emoji and stickers.
/// Part of [`ClientPort`](super::ClientPort).
pub trait ImagePacksPort {
    /// The packs in `rooms`.
    fn image_packs(
        &self,
        rooms: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<RawPack>, ClientPortError>> {
        let _ = rooms;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: OPERATION,
            })
        })
    }

    /// Send `sticker`.
    fn send_sticker(
        &self,
        sticker: OutgoingSticker,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = sticker;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: STICKER,
            })
        })
    }

    /// Use the pack `id` in every room, or stop that.
    fn use_pack(&self, id: PackId, on: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (id, on);
        Box::pin(async { Err(ClientPortError::Unsupported { operation: USE }) })
    }

    /// The packs of the room `room_id`, and whether the account may change them.
    fn room_packs(&self, room_id: String) -> BoxFuture<'static, Result<RoomPacks, ClientPortError>> {
        let _ = room_id;
        Box::pin(async { Err(ClientPortError::Unsupported { operation: OPERATION }) })
    }

    /// Make the pack `id` be `content`, or take it away with `None`. `false`, and nothing done,
    /// when it no longer holds `was`.
    fn set_pack(
        &self,
        id: PackId,
        was: Option<String>,
        content: Option<String>,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        drop((id, was, content));
        Box::pin(async { Err(ClientPortError::Unsupported { operation: CHANGE }) })
    }

    /// Upload `bytes`, a picture for a pack, and return its address.
    fn upload_emoji(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<String, ClientPortError>> {
        let _ = bytes;
        Box::pin(async { Err(ClientPortError::Unsupported { operation: CHANGE }) })
    }

    /// The packs the account uses in every room.
    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: OPERATION,
            })
        })
    }
}

impl<T: ImagePacksPort + ?Sized> ImagePacksPort for std::sync::Arc<T> {
    fn image_packs(
        &self,
        rooms: Vec<String>,
    ) -> BoxFuture<'static, Result<Vec<RawPack>, ClientPortError>> {
        (**self).image_packs(rooms)
    }

    fn send_sticker(
        &self,
        sticker: OutgoingSticker,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_sticker(sticker)
    }

    fn use_pack(&self, id: PackId, on: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).use_pack(id, on)
    }

    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        (**self).used_packs()
    }

    fn room_packs(&self, room_id: String) -> BoxFuture<'static, Result<RoomPacks, ClientPortError>> {
        (**self).room_packs(room_id)
    }

    fn set_pack(
        &self,
        id: PackId,
        was: Option<String>,
        content: Option<String>,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        (**self).set_pack(id, was, content)
    }

    fn upload_emoji(&self, bytes: Vec<u8>) -> BoxFuture<'static, Result<String, ClientPortError>> {
        (**self).upload_emoji(bytes)
    }
}
