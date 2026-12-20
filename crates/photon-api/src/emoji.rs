//! The emoji picker's data (spec 017 T019): what a search finds, every emoji by category, and
//! the ones reacted with most recently. How the grid is laid out stays with each GUI.
//!
//! Every glyph, name and shortcode is a `&'static str` from the core's emoji table, so a list
//! of results copies no text.

use std::sync::Arc;

/// What a run of results is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EmojiSection {
    /// The emoji reacted with most recently from the picker, newest first.
    Recent,
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
    /// What a search matched, best first. It has no header.
    Matches,
}

impl EmojiSection {
    /// Every section a tab jumps to, in the order the picker lists them.
    pub const TABS: [Self; 10] = [
        Self::Recent,
        Self::Smileys,
        Self::People,
        Self::Animals,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    /// The header over the section.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Recent => "Recently used",
            Self::Smileys => "Smileys & emotion",
            Self::People => "People & body",
            Self::Animals => "Animals & nature",
            Self::Food => "Food & drink",
            Self::Travel => "Travel & places",
            Self::Activities => "Activities",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
            Self::Matches => "Matches",
        }
    }

    /// The glyph on the section's tab.
    #[must_use]
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Recent => "🕘",
            Self::Smileys => "😀",
            Self::People => "👋",
            Self::Animals => "🐶",
            Self::Food => "🍔",
            Self::Travel => "✈️",
            Self::Activities => "⚽",
            Self::Objects => "💡",
            Self::Symbols => "🔣",
            Self::Flags => "🏁",
            Self::Matches => "🔍",
        }
    }

    /// Whether the section is drawn under a header: all but a search's matches.
    #[must_use]
    pub const fn has_header(self) -> bool {
        !matches!(self, Self::Matches)
    }
}

/// One emoji the picker offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiCell {
    /// What a reaction with it sends.
    pub glyph: &'static str,
    /// Such as "rocket".
    pub name: &'static str,
    /// Such as "rocket", for `:rocket:`, when it has one.
    pub shortcode: Option<&'static str>,
    /// The category it belongs to, whichever run it is listed in.
    pub category: EmojiSection,
}

/// Results `start..start + len` of an [`EmojiVm`] make up one section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiRun {
    pub section: EmojiSection,
    pub start: usize,
    pub len: usize,
}

/// What the picker lists: the results in order, and the runs that cover them, in order. A run
/// may be empty, such as the recent emoji before any reaction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmojiVm {
    pub results: Arc<[EmojiCell]>,
    pub runs: Arc<[EmojiRun]>,
}

/// The emoji picker's data.
pub trait EmojiApi: Sized {
    /// What `query` finds, by name or shortcode, best first, as one [`EmojiSection::Matches`]
    /// run. With a blank query: the recent emoji, then every emoji by category.
    fn emoji(&self, query: &str) -> EmojiVm;

    /// `glyph` was reacted with from the picker: it comes first among the recent emoji, which
    /// the core keeps between launches. Not an emoji: nothing changes.
    fn emoji_used(&self, glyph: &str);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tab_has_a_header_and_an_icon_of_its_own() {
        let icons: std::collections::HashSet<_> =
            EmojiSection::TABS.iter().map(|tab| tab.icon()).collect();
        assert_eq!(icons.len(), EmojiSection::TABS.len());
        assert!(EmojiSection::TABS.iter().all(|tab| tab.has_header()));
        assert!(!EmojiSection::Matches.has_header());
        assert_eq!(EmojiSection::Food.title(), "Food & drink");
    }
}
