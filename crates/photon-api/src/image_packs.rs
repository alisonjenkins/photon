//! Packs of custom emoji (spec 021 M21): those of a room, of the spaces it is in, and those the
//! account uses everywhere.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::DraftId;
use crate::RoomId;
use crate::emoji::PickedEmoji;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What a picture of a pack is used as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackUse {
    /// In the text of a message.
    Emoji,
    /// As a message of its own.
    Sticker,
}

/// Which pack it is: the room it is in, and its key there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackRef {
    pub room: RoomId,
    pub key: Arc<str>,
}

/// The pictures one pack has for one use, never none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackVm {
    pub id: PackRef,
    /// It can be used in every room, not only in its own and those of its space.
    pub everywhere: bool,
    /// What the pack is called.
    pub name: Arc<str>,
    pub pictures: Arc<[PickedEmoji]>,
}

/// What the packs have for a draft.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PacksVm {
    /// The packs used everywhere, then the room's, then those of the spaces it is in.
    pub packs: Arc<[PackVm]>,
    /// The room is encrypted, which these pictures are not.
    pub unencrypted: bool,
}

/// The sticker was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StickerNotSent;

impl fmt::Display for StickerNotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(tr!("The sticker was not sent."))
    }
}

impl std::error::Error for StickerNotSent {}

/// Whether a pack can be used in every room was not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackNotKept;

impl fmt::Display for PackNotKept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(tr!("This was not saved. Try again."))
    }
}

impl std::error::Error for PackNotKept {}

/// The packs of custom emoji and stickers.
pub trait ImagePacksApi {
    /// Offer the pack `pack` no more, wherever it is. Its pictures still show in messages. The
    /// privacy page offers it again.
    fn hide_pack(&self, pack: &PackRef);

    /// The pictures of packs for `kind` whose name or words hold `query`, all with a blank one,
    /// that can be put in draft `id`. As read last.
    fn packs(&self, id: &DraftId, kind: PackUse, query: &str) -> PacksVm;

    /// Read the packs that can be used in draft `id`. `None` while what was read before still
    /// counts. Once it ends, [`Self::packs`] has them.
    fn read_packs(&self, s: &Session<SignedIn>, id: &DraftId) -> Option<BoxFuture<()>>;

    /// Send `sticker`, one of [`Self::packs`], to the room or thread of draft `id`, as an
    /// answer to the message the draft answers. What is written in the draft stays there.
    fn send_sticker(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        sticker: &PickedEmoji,
    ) -> BoxFuture<Result<(), StickerNotSent>>;

    /// Use the pack `pack` in every room on all the account's devices, or only where it is. Once
    /// it is kept, [`Self::read_packs`] reads anew.
    fn use_pack(
        &self,
        s: &Session<SignedIn>,
        pack: &PackRef,
        everywhere: bool,
    ) -> BoxFuture<Result<(), PackNotKept>>;

    /// Read the packs that can be used in draft `id`, once a `:` that may start a name is typed
    /// with the caret at byte `caret` of `text`. `None` while what was read before still counts.
    /// Once it ends, [`EmojiApi::suggest_emoji`](crate::emoji::EmojiApi::suggest_emoji) offers them.
    fn read_image_packs(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        text: &str,
        caret: usize,
    ) -> Option<BoxFuture<()>>;
}
