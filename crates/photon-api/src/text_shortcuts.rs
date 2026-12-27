//! The user's own text shortcuts: a short word that turns into a longer text while they write.

/// What goes in place of a short word.
#[derive(Clone, PartialEq, Eq)]
pub struct LongerText {
    /// Where the short word and the character that ends it are in the text, in bytes.
    pub start: usize,
    pub end: usize,
    /// The longer text, with that character after it.
    pub text: String,
}

// What the user writes stays out of logs.
impl std::fmt::Debug for LongerText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LongerText").finish_non_exhaustive()
    }
}

/// Finds the user's text shortcuts in what they write.
pub trait TextShortcutsApi {
    /// The character just typed before byte `caret` of `text` ends a word: what goes in place of
    /// that word, when it is one of the user's shortcuts.
    fn longer_text(&self, text: &str, caret: usize) -> Option<LongerText>;
}
