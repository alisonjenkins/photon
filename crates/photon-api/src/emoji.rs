//! The emoji picker's data (spec 017 T019): what a search finds, every emoji by category, and
//! the ones reacted with most recently. How the grid is laid out stays with each GUI.
//!
//! Every glyph, name and shortcode is a `&'static str` from the core's emoji table, so a list
//! of results copies no text.

use photon_text::tr;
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
    pub fn title(self) -> &'static str {
        match self {
            Self::Recent => tr!("Recently used"),
            Self::Smileys => tr!("Smileys & emotion"),
            Self::People => tr!("People & body"),
            Self::Animals => tr!("Animals & nature"),
            Self::Food => tr!("Food & drink"),
            Self::Travel => tr!("Travel & places"),
            Self::Activities => tr!("Activities"),
            Self::Objects => tr!("Objects"),
            Self::Symbols => tr!("Symbols"),
            Self::Flags => tr!("Flags"),
            Self::Matches => tr!("Matches"),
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
    /// What was searched for, to react with as it is; `None` when nothing was, and when it is
    /// too long for a reaction.
    pub text: Option<Arc<str>>,
}

/// The most emoji a typed `:name` offers at once.
pub const SUGGESTED_EMOJI: usize = 8;

/// One emoji a typed `:name` offers, and the name it matched under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiSuggestion {
    pub glyph: &'static str,
    /// The name between the colons of `:arrow_up:`.
    pub shortcode: String,
}

/// What the `:name` over bytes `start..end` of a message offers, best first, at most
/// [`SUGGESTED_EMOJI`] and never none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiSuggestions {
    pub start: usize,
    pub end: usize,
    /// A space already follows the name.
    pub spaced: bool,
    pub results: Arc<[EmojiSuggestion]>,
}

impl EmojiSuggestions {
    /// What picking result `index` puts in: the emoji, and a space unless one follows.
    #[must_use]
    pub fn pick(&self, index: usize) -> Option<EmojiPick> {
        let picked = self.results.get(index)?;
        let space = if self.spaced { "" } else { " " };
        Some(EmojiPick {
            start: self.start,
            end: self.end,
            text: format!("{}{space}", picked.glyph),
        })
    }
}

/// An emoji for a typed name: put `text` over bytes `start..end` of the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiPick {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// The reactions offered at one press.
pub type QuickReactions = [&'static str; 6];

/// The reactions offered before any others were used.
pub const QUICK_REACTIONS: QuickReactions = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The emoji picker's data, and emoji typed by name.
pub trait EmojiApi: Sized {
    /// What `query` finds, by name or shortcode, best first, as one [`EmojiSection::Matches`]
    /// run. With a blank query: the recent emoji, then every emoji by category.
    fn emoji(&self, query: &str) -> EmojiVm;

    /// `glyph` was reacted with: it comes first among the recent emoji, which the core keeps
    /// between launches. Not an emoji: nothing changes.
    fn emoji_used(&self, glyph: &str);

    /// The reactions a message's action bar offers at one press: those the user chose in the
    /// settings, then those used last, filled up with [`QUICK_REACTIONS`]. One that stays among them stays in its place.
    fn quick_reactions(&self) -> QuickReactions;

    /// The `:` just typed before byte `caret` of `text` may close a name, as in `:arrow_up:`:
    /// the emoji to put over it, if so.
    fn finish_emoji(&self, text: &str, caret: usize) -> Option<EmojiPick>;

    /// The emoji to offer while a `:name` is typed with the caret at byte `caret` of `text`.
    /// Never at the same place as an `@` of the mention list.
    fn suggest_emoji(&self, text: &str, caret: usize) -> Option<EmojiSuggestions>;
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
