//! [`EmojiApi`](photon_api) for [`Core`].

use std::sync::Arc;

use crate::Core;
use crate::settings::sections::appearance;
use crate::shortcodes;
use photon_api::Observable;
use photon_api::emoji::EmojiApi;
use photon_api::emoji::EmojiPick;
use photon_api::emoji::EmojiSuggestions;
use photon_api::emoji::EmojiVm;

impl<P> Core<P> {
    /// Offer the reactions that the user chose, which may follow the ones picked last.
    pub(crate) fn offer_quick_reactions(&self) {
        let chosen = appearance::quick_reactions(&self.settings);
        self.quick_reactions
            .publish(chosen.offered(&self.emoji.recent()));
    }
}

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query)
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
        self.offer_quick_reactions();
    }

    fn quick_reactions(&self) -> &Observable<Arc<[Arc<str>]>> {
        &self.quick_reactions
    }

    fn finish_emoji(&self, text: &str, caret: usize) -> Option<EmojiPick> {
        shortcodes::finish(text, caret)
    }

    fn suggest_emoji(&self, text: &str, caret: usize) -> Option<EmojiSuggestions> {
        shortcodes::suggest(text, caret)
    }
}
