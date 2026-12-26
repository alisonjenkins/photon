//! Packs of custom emoji and stickers in the fake's rooms.

use std::collections::BTreeSet;

use super::FakeClient;
use super::FakeError;
use super::Operation;
use crate::ItemContent;
use crate::Media;
use crate::OutgoingSticker;
use crate::PackId;
use crate::RawPack;

impl FakeClient {
    /// Put the pack `key`, whose content is `content`, in `room_id`.
    #[must_use]
    pub fn with_image_pack(self, room_id: &str, key: &str, content: &str) -> Self {
        self.set_image_pack(room_id, key, content);
        self
    }

    /// As [`Self::with_image_pack`], while the client is in use.
    pub fn set_image_pack(&self, room_id: &str, key: &str, content: &str) {
        let id = PackId {
            room_id: room_id.to_owned(),
            key: key.to_owned(),
        };
        self.state().image_packs.insert(id, content.to_owned());
    }

    /// Use the pack `key` of `room_id` everywhere.
    #[must_use]
    pub fn with_used_pack(self, room_id: &str, key: &str) -> Self {
        let id = PackId {
            room_id: room_id.to_owned(),
            key: key.to_owned(),
        };
        self.state().used_packs.insert(id);
        self
    }

    /// The packs in `rooms`.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::ImagePacks`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn image_packs(&self, rooms: &[String]) -> Result<Vec<RawPack>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ImagePacks)?;
        Self::signed_in(&state, Operation::ImagePacks)?;
        let in_room = |room: &String| {
            let packs = state.image_packs.iter();
            packs
                .filter(|(id, _)| id.room_id == *room)
                .map(|(id, content)| RawPack {
                    id: id.clone(),
                    content: content.clone(),
                })
                .collect::<Vec<_>>()
        };
        Ok(rooms.iter().flat_map(in_room).collect())
    }

    /// Send `sticker`.
    ///
    /// # Errors
    /// As [`Self::send_message`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_sticker(&self, sticker: &OutgoingSticker) -> Result<(), FakeError> {
        let content = ItemContent::Sticker {
            body: sticker.sticker.says.clone(),
            media: Media::plain(&sticker.sticker.address),
            moves: false,
        };
        self.append_own(
            &sticker.room_id,
            Operation::SendMessage,
            content,
            sticker.thread_root.as_deref(),
            sticker.in_reply_to.as_deref(),
        )
    }

    /// The packs used everywhere.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::ImagePacks`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn used_packs(&self) -> Result<BTreeSet<PackId>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ImagePacks)?;
        Self::signed_in(&state, Operation::ImagePacks)?;
        Ok(state.used_packs.clone())
    }

    /// Use the pack `id` in every room, or stop that.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::ImagePacks`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn use_pack(&self, id: PackId, on: bool) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ImagePacks)?;
        Self::signed_in(&state, Operation::ImagePacks)?;
        if on {
            state.used_packs.insert(id);
        } else {
            state.used_packs.remove(&id);
        }
        Ok(())
    }
}
