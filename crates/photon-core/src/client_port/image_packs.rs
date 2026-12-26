//! Packs of custom emoji and stickers.

use std::collections::BTreeSet;

use photon_client::OutgoingSticker;
use photon_client::PackId;
use photon_client::RawPack;
use photon_platform::BoxFuture;

use super::ClientPortError;

/// What a failed request was doing, for the words on screen.
pub(super) const OPERATION: &str = "Reading custom emoji";
pub(super) const STICKER: &str = "Sending the sticker";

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

    fn used_packs(&self) -> BoxFuture<'static, Result<BTreeSet<PackId>, ClientPortError>> {
        (**self).used_packs()
    }
}
