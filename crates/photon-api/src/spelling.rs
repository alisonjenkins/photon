//! Checking the spelling of what the user writes (spec 021, D5).

use std::ops::Range;
use std::sync::Arc;

use crate::DraftId;
use crate::session::BoxFuture;

/// What can be done about a misspelled word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingFixes {
    /// Where the word is in the text, in bytes.
    pub at: Range<usize>,
    /// The word as written.
    pub word: Arc<str>,
    /// What it may have been meant to be, likeliest first. Can be empty.
    pub words: Vec<Arc<str>>,
}

/// Checks spelling, with the dictionaries installed on this device.
pub trait SpellingApi {
    /// Where `text`, which `draft` holds, has misspelled words, in bytes and in order. The word
    /// that ends at byte `typing` is still being typed, so it is none yet, and the names of the
    /// people mentioned are none. Finds nothing until the dictionary is loaded.
    fn misspelled(&self, draft: &DraftId, text: &str, typing: Option<usize>) -> Vec<Range<usize>>;

    /// Loads the dictionary the settings ask for, or `None` when there is nothing to load. To
    /// be asked for as the user writes, so nobody who does not pays for it.
    fn load_spelling(&self) -> Option<BoxFuture<()>>;

    /// What can be done about the word at byte `caret` of `text`, which `draft` holds; `None`
    /// when it is not misspelled.
    fn fix_spelling(
        &self,
        draft: &DraftId,
        text: &str,
        caret: usize,
    ) -> Option<BoxFuture<SpellingFixes>>;

    /// `word` is right from now on.
    fn learn_word(&self, word: &str);
}
