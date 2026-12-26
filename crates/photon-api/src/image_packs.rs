//! Packs of custom emoji (spec 021 M21): those of a room, of the spaces it is in, and those the
//! account uses everywhere.

use crate::DraftId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// Reading the packs of custom emoji.
pub trait ImagePacksApi {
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
