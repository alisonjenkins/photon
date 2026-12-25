//! The user's own choice of reactions to offer in one press (backlog B51).

use emojis::Emoji;
use photon_api::emoji::QUICK_REACTIONS;
use photon_api::emoji::QuickReactions;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;

/// How many can be chosen: as many as are offered.
const MOST: usize = QUICK_REACTIONS.len();

/// The most characters that one emoji has.
const LONGEST: usize = 12;

/// The reactions that keep the first places, in the order the user typed them. Kept as that
/// text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnReactions([Option<&'static Emoji>; MOST]);

impl OwnReactions {
    /// The first emoji of `text`, each once, also those written as `:name:`. Everything else
    /// is left out.
    #[must_use]
    pub fn typed(text: &str) -> Self {
        let mut own = Self::default();
        let mut free = own.0.iter_mut();
        let mut taken = Vec::with_capacity(MOST);
        for emoji in emoji_in(text) {
            if taken.contains(&emoji) {
                continue;
            }
            let Some(place) = free.next() else {
                break;
            };
            *place = Some(emoji);
            taken.push(emoji);
        }
        own
    }

    fn iter(&self) -> impl Iterator<Item = &'static Emoji> + '_ {
        self.0.iter().copied().flatten()
    }

    /// The text that [`Self::typed`] reads them from.
    #[must_use]
    pub fn text(&self) -> String {
        let glyphs: Vec<&str> = self.iter().map(Emoji::as_str).collect();
        glyphs.join(" ")
    }

    /// What to offer: these, each drawn by `glyph`, then those of `others` that are not
    /// among them.
    #[must_use]
    pub fn before(
        &self,
        others: QuickReactions,
        glyph: impl Fn(&'static Emoji) -> &'static str,
    ) -> QuickReactions {
        let mut offered: Vec<&'static str> = Vec::with_capacity(MOST);
        for each in self.iter().map(glyph).chain(others) {
            if !offered.contains(&each) {
                offered.push(each);
            }
        }
        let mut offered = offered.into_iter();
        others.map(|other| offered.next().unwrap_or(other))
    }
}

impl Serialize for OwnReactions {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for OwnReactions {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(Self::typed(&String::deserialize(from)?))
    }
}

/// The emoji in `text`, in order, also those written as `:name:`. Everything else is left out.
fn emoji_in(text: &str) -> Vec<&'static Emoji> {
    let mut found = Vec::new();
    for word in text.split_whitespace() {
        let name = word
            .strip_prefix(':')
            .and_then(|rest| rest.strip_suffix(':'));
        if let Some(emoji) = name.and_then(emojis::get_by_shortcode) {
            found.push(emoji);
            continue;
        }
        let mut rest = word;
        while let Some(first) = rest.chars().next() {
            let ends = rest
                .char_indices()
                .map(|(at, c)| at.saturating_add(c.len_utf8()))
                .take(LONGEST);
            // The longest one that starts here, so a family is not taken for its first member.
            let longest = ends
                .filter_map(|end| Some((end, emojis::get(rest.get(..end)?)?)))
                .last();
            let taken = longest.map_or_else(|| first.len_utf8(), |(end, emoji)| {
                found.push(emoji);
                end
            });
            rest = rest.get(taken..).unwrap_or_default();
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(typed: &str) -> QuickReactions {
        OwnReactions::typed(typed).before(QUICK_REACTIONS, Emoji::as_str)
    }

    #[test]
    fn with_none_of_ones_own_the_others_are_offered() {
        assert_eq!(offered(""), QUICK_REACTIONS);
        assert_eq!(offered("nothing here, 5 #"), QUICK_REACTIONS);
    }

    #[test]
    fn ones_own_come_first_and_the_others_fill_up() {
        assert_eq!(offered("🚀 😂"), ["🚀", "😂", "👍", "❤️", "😮", "😢"]);
    }

    #[test]
    fn two_that_look_the_same_are_offered_once() {
        let own = OwnReactions::typed("👍👍🏽");
        let offered = own.before(QUICK_REACTIONS, |_| "👍🏽");
        assert_eq!(offered, ["👍🏽", "👍", "❤️", "😂", "😮", "😢"]);
    }

    #[test]
    fn they_are_read_with_and_without_spaces_and_by_name() {
        let read = |typed: &str| OwnReactions::typed(typed).text();
        assert_eq!(read("👀🙏 :rocket: nice"), "👀 🙏 🚀");
        // One emoji of several characters is one reaction.
        assert_eq!(read("👩\u{200d}🚀👍🏽"), "👩\u{200d}🚀 👍🏽");
    }

    #[test]
    fn at_most_six_are_kept_and_each_once() {
        let six = ["😀", "😁", "😂", "🤣", "😃", "😄"];
        assert_eq!(offered("😀😀😁😂🤣😃😄😅"), six);
    }
}
