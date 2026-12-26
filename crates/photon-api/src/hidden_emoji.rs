//! Hiding a custom emoji or a sticker everywhere (spec 021 M21).
//!
//! One hidden shows its name in every message, from anyone, and is not fetched. The privacy page
//! shows them all again.

use crate::media::MediaKey;

/// Hiding custom emoji and stickers one at a time.
pub trait HiddenEmojiApi {
    /// Show the name of `picture` in its place from now on, in every room.
    fn hide_emoji(&self, picture: &MediaKey);
}
