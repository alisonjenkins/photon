//! [`EmojiApi`](photon_api) for [`Core`].

use crate::Core;
use crate::shortcodes;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::EmojiVm;
use photon_api::emoji::QuickReactions;

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query)
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
    }

    fn finish_emoji(&self, text: &str, caret: usize) -> Option<EmojiPick> {
        shortcodes::finish(text, caret)
    }

    fn quick_reactions(&self) -> QuickReactions {
        self.emoji.quick()
    }

    fn suggest_emoji(&self, text: &str, caret: usize) -> Option<EmojiSuggestions> {
        shortcodes::suggest(text, caret)
    }
}
