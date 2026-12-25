//! [`EmojiApi`](photon_api) for [`Core`].

use crate::Core;
use crate::emoji::toned;
use crate::settings::sections::appearance;
use crate::shortcodes;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::EmojiVm;
use photon_api::emoji::QuickReactions;

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query, appearance::skin_tone(&self.settings))
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
    }

    fn finish_emoji(&self, text: &str, caret: usize) -> Option<EmojiPick> {
        shortcodes::finish(text, caret, appearance::skin_tone(&self.settings))
    }

    fn quick_reactions(&self) -> QuickReactions {
        let tone = appearance::skin_tone(&self.settings);
        appearance::own_reactions(&self.settings)
            .before(self.emoji.quick(tone), |emoji| toned(emoji, tone).as_str())
    }

    fn suggest_emoji(&self, text: &str, caret: usize) -> Option<EmojiSuggestions> {
        shortcodes::suggest(text, caret, appearance::skin_tone(&self.settings))
    }
}
