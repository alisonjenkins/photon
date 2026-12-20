//! [`EmojiApi`](photon_api) for [`Core`].

use crate::Core;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiVm;

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query)
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
    }
}
