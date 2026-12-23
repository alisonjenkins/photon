//! [`SpellingApi`](photon_api) for [`Core`].

use std::ops::Range;
use std::sync::Arc;

use photon_api::DraftId;
use photon_api::drafts::MentionSpan;
use photon_api::session::BoxFuture;
use photon_api::spelling::SpellingApi;
use photon_api::spelling::SpellingFixes;
use photon_platform::dictionaries::Dictionaries;

use crate::Core;

impl<P> SpellingApi for Core<P> {
    fn misspelled(&self, draft: &DraftId, text: &str, typing: Option<usize>) -> Vec<Range<usize>> {
        let mut wrong = self.spelling.misspelled(text, typing);
        if !wrong.is_empty() {
            let mentions = self.mentions.outgoing(draft, text);
            wrong.retain(|at| {
                let apart = |name: &MentionSpan| at.end <= name.start || name.end <= at.start;
                mentions.iter().all(apart)
            });
        }
        wrong
    }

    fn load_spelling(&self) -> Option<BoxFuture<()>> {
        self.spelling.load()
    }

    fn fix_spelling(
        &self,
        draft: &DraftId,
        text: &str,
        caret: usize,
    ) -> Option<BoxFuture<SpellingFixes>> {
        let at = self
            .misspelled(draft, text, None)
            .into_iter()
            .find(|at| at.start <= caret && caret <= at.end)?;
        self.spelling.fixes(text, at)
    }

    fn learn_word(&self, word: &str) {
        self.spelling.learn(word);
    }
}

impl<P> Core<P> {
    /// Check spelling with `dictionaries`, and offer its settings.
    pub fn use_dictionaries(&self, dictionaries: Arc<dyn Dictionaries>) {
        self.spelling.wire(dictionaries, Arc::clone(&self.settings));
    }
}
