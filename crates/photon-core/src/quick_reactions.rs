//! The reactions a message offers in one press: the usual six, the ones picked last, or the
//! user's own (backlog B51).

use std::sync::Arc;

use emojis::Emoji;
use photon_api::settings::{Edit, Row};
use serde::{Deserialize, Serialize};

use crate::settings::Applied;

/// The reactions offered until the user chooses others.
pub const USUAL: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The most characters that one emoji has.
const LONGEST: usize = 12;

const FROM: &str = "quick-reactions";
const OWN: &str = "own-quick-reactions";

/// Where the reactions come from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Source {
    /// [`USUAL`].
    #[default]
    Usual,
    /// The ones picked last in the emoji picker, then the usual ones.
    Recent,
    /// The ones the user typed.
    Own,
}

const SOURCES: [(Source, &str); 3] = [
    (Source::Usual, "The usual six"),
    (Source::Recent, "The ones I picked last"),
    (Source::Own, "My own"),
];

/// What the user chose, as kept with the appearance settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickReactions {
    source: Source,
    own: Vec<String>,
}

impl QuickReactions {
    /// The reactions to offer, given the emoji picked last, newest first.
    #[must_use]
    pub fn offered(&self, recent: &[&'static Emoji]) -> Arc<[Arc<str>]> {
        let own: Vec<&str> = match self.source {
            Source::Usual => Vec::new(),
            Source::Recent => recent.iter().map(|emoji| emoji.as_str()).collect(),
            // A file can hold anything; only emoji are offered.
            Source::Own => self.own.iter().flat_map(|text| emoji_in(text)).collect(),
        };
        // The user's own stand alone; anything else is filled up to six.
        let fill = !(self.source == Source::Own && !own.is_empty());
        let mut offered: Vec<&str> = Vec::with_capacity(USUAL.len());
        for glyph in own.into_iter().chain(USUAL.into_iter().filter(|_| fill)) {
            if offered.len() < USUAL.len() && !offered.contains(&glyph) {
                offered.push(glyph);
            }
        }
        offered.into_iter().map(Arc::from).collect()
    }

    /// The rows on the appearance page.
    pub fn rows(&self) -> Vec<Row> {
        let selected = SOURCES
            .iter()
            .position(|(source, _)| *source == self.source)
            .unwrap_or_default();
        let labels = SOURCES.map(|(_, label)| label);
        let mut rows = vec![
            Row::choice(FROM, "Quick reactions", labels, selected)
                .hint("The emoji a message offers beside its Reply."),
        ];
        if self.source == Source::Own {
            let own = self.own.join(" ");
            rows.push(
                Row::text(OWN, "My quick reactions", own, USUAL.join(" "))
                    .hint("Up to six emoji, or names such as :rocket:. Press Enter to keep them."),
            );
        }
        rows
    }

    /// Takes `edit` if `row` is one of these.
    pub fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            (FROM, Edit::Choose(index)) => SOURCES.get(*index).map_or(Applied::NotMine, |chosen| {
                Applied::of(&mut self.source, chosen.0)
            }),
            (OWN, Edit::Text(typed)) => {
                let mut own: Vec<String> = Vec::new();
                for glyph in emoji_in(typed) {
                    if own.len() < USUAL.len() && !own.iter().any(|kept| kept == glyph) {
                        own.push(glyph.to_owned());
                    }
                }
                Applied::of(&mut self.own, own)
            }
            _ => Applied::NotMine,
        }
    }
}

/// The emoji in `text`, in order, also those written as `:name:`. Everything else is left out.
fn emoji_in(text: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for word in text.split_whitespace() {
        let name = word
            .strip_prefix(':')
            .and_then(|rest| rest.strip_suffix(':'));
        if let Some(emoji) = name.and_then(emojis::get_by_shortcode) {
            found.push(emoji.as_str());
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
            let taken = longest.map_or(first.len_utf8(), |(end, emoji)| {
                found.push(emoji.as_str());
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

    fn own(typed: &str) -> QuickReactions {
        let mut quick = QuickReactions::default();
        assert_eq!(quick.apply(FROM, &Edit::Choose(2)), Applied::Changed);
        quick.apply(OWN, &Edit::Text(typed.to_owned()));
        quick
    }

    fn offered(quick: &QuickReactions, recent: &[&'static Emoji]) -> Vec<String> {
        quick
            .offered(recent)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn the_usual_six_are_offered_until_others_are_chosen() {
        let recent: Vec<_> = emojis::get("🚀").into_iter().collect();
        assert_eq!(offered(&QuickReactions::default(), &recent), USUAL);
    }

    #[test]
    fn the_ones_picked_last_come_first_and_the_usual_fill_up() {
        let mut quick = QuickReactions::default();
        quick.apply(FROM, &Edit::Choose(1));
        let recent: Vec<_> = ["🚀", "😂"].into_iter().filter_map(emojis::get).collect();
        assert_eq!(
            offered(&quick, &recent),
            ["🚀", "😂", "👍", "❤️", "😮", "😢"]
        );
    }

    #[test]
    fn ones_own_are_read_with_and_without_spaces_and_by_name() {
        assert_eq!(offered(&own("👀🙏 :rocket: nice"), &[]), ["👀", "🙏", "🚀"]);
        // One emoji of several characters is one reaction.
        assert_eq!(offered(&own("👩‍🚀👍🏽"), &[]), ["👩‍🚀", "👍🏽"]);
    }

    #[test]
    fn ones_own_are_at_most_six_and_each_once() {
        let six = ["😀", "😁", "😂", "🤣", "😃", "😄"];
        assert_eq!(offered(&own("😀😀😁😂🤣😃😄😅"), &[]), six);
    }

    #[test]
    fn with_none_of_ones_own_the_usual_are_offered() {
        assert_eq!(offered(&own("nothing here"), &[]), USUAL);
    }

    #[test]
    fn the_field_for_ones_own_shows_only_while_they_are_chosen() {
        assert_eq!(QuickReactions::default().rows().len(), 1);
        assert_eq!(own("👀").rows().len(), 2);
    }
}
