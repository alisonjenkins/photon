//! The user's own text shortcuts (spec 021, M15): their settings page, and finding them in what
//! is written.
//!
//! What they stand for is the user's own text, so nothing here logs it.

use std::collections::BTreeMap;

use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::text_shortcuts::LongerText;
use photon_text::tr;
use serde::Deserialize;
use serde::Serialize;

use crate::settings::Applied;
use crate::settings::Setting;
use crate::settings::SettingsPage;
use crate::settings::transfer::Moved;
use crate::shortcodes::in_code;

/// The page's place in the list: after the spelling.
pub const PAGE: PageInfo = PageInfo {
    id: "text-shortcuts",
    title: "Text shortcuts",
    group: PageGroup::App,
    order: 23,
};

const NEW: &str = "new";
const REMOVE: &str = "remove";

/// The row of each shortcut, in order. There can be no more than this.
const ROWS: [&str; 30] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29",
];

/// The longest short word, in characters.
const MAX_SHORT: usize = 32;
/// The longest text one stands for, in characters.
const MAX_LONG: usize = 2000;

/// Each short word, and what it stands for.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextShortcuts {
    texts: BTreeMap<String, String>,
}

impl std::fmt::Debug for TextShortcuts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextShortcuts")
            .field("count", &self.texts.len())
            .finish_non_exhaustive()
    }
}

/// The user's shortcuts travel to another computer.
#[must_use]
pub const fn moved() -> Moved {
    Moved::whole::<TextShortcuts>()
}

impl Setting for TextShortcuts {
    const KEY: &'static str = "text-shortcuts";
}

impl TextShortcuts {
    /// What goes in place of the word that the character before byte `caret` of `text` ends.
    /// Code between backticks is left as typed.
    #[must_use]
    pub fn longer(&self, text: &str, caret: usize) -> Option<LongerText> {
        let head = text.get(..caret)?;
        let (end, typed) = head.char_indices().next_back()?;
        if !ends_a_word(typed) {
            return None;
        }
        let head = head.get(..end)?;
        let start = head
            .char_indices()
            .rfind(|(_, letter)| letter.is_whitespace())
            .map_or(0, |(at, space)| at.saturating_add(space.len_utf8()));
        let longer = self.texts.get(head.get(start..)?)?;
        (!in_code(head.get(..start)?)).then(|| LongerText {
            start,
            end: caret,
            text: format!("{longer}{typed}"),
        })
    }

    /// Keep what `typed` says, such as `brb = be right back`, in place of an older shortcut of
    /// that word.
    fn learn(&mut self, typed: &str) -> Applied {
        let typed = typed.trim();
        let Some((short, longer)) = typed
            .split_once('=')
            .or_else(|| typed.split_once(char::is_whitespace))
        else {
            return Applied::Unchanged;
        };
        let (short, longer) = (short.trim(), longer.trim());
        let known = self.texts.contains_key(short);
        if short.is_empty()
            || longer.is_empty()
            || short.contains(char::is_whitespace)
            || short.chars().count() > MAX_SHORT
            || (!known && self.texts.len() >= ROWS.len())
        {
            return Applied::Unchanged;
        }
        let longer: String = longer.chars().take(MAX_LONG).collect();
        let before = self.texts.insert(short.to_owned(), longer);
        if before.as_ref() == self.texts.get(short) {
            Applied::Unchanged
        } else {
            Applied::Changed
        }
    }
}

/// Whether typing `letter` after a word ends it.
const fn ends_a_word(letter: char) -> bool {
    matches!(letter, ' ' | '.' | ',' | '!' | '?')
}

impl SettingsPage for TextShortcuts {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        let new = if self.texts.len() < ROWS.len() {
            Row::text(NEW, "New shortcut", "", "brb = be right back").hint(
                "Type a short word, = and what it stands for, then press Enter. In a message the \
                 short word turns into the longer text as you type a space, a dot, a comma, ! or \
                 ? after it.",
            )
        } else {
            Row::note(
                NEW,
                "There is no room for more shortcuts. Remove one to add another.",
            )
        };
        let kept = ROWS.iter().zip(&self.texts).map(|(id, (short, longer))| {
            // In quotes, or a word Photon has itself would show in the user's language.
            Row::value(id, format!("“{short}”"), longer.as_str()).action(REMOVE, tr!("Remove"))
        });
        std::iter::once(new).chain(kept).collect()
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match edit {
            Edit::Text(typed) if row == NEW => self.learn(typed),
            Edit::Action(REMOVE) => {
                let at = ROWS.iter().position(|id| *id == row);
                let short = at.and_then(|at| self.texts.keys().nth(at).cloned());
                let gone = short.and_then(|short| self.texts.remove(&short));
                gone.map_or(Applied::NotMine, |_| Applied::Changed)
            }
            _ => Applied::NotMine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(typed: &[&str]) -> TextShortcuts {
        let mut shortcuts = TextShortcuts::default();
        for typed in typed {
            shortcuts.apply(NEW, &Edit::Text((*typed).to_owned()));
        }
        shortcuts
    }

    /// `text` once its last character was typed.
    fn typed(text: &str) -> String {
        let shortcuts = with(&["brb = be right back", "omw on my way"]);
        shortcuts.longer(text, text.len()).map_or_else(
            || text.to_owned(),
            |put| {
                let mut text = text.to_owned();
                text.replace_range(put.start..put.end, &put.text);
                text
            },
        )
    }

    #[test]
    fn a_short_word_turns_into_its_text_once_it_ends() {
        assert_eq!(typed("brb "), "be right back ");
        assert_eq!(typed("é brb,"), "é be right back,");
        assert_eq!(typed("so\nomw!"), "so\non my way!");
    }

    #[test]
    fn other_words_and_code_stay_as_typed() {
        for text in [
            "brb",
            "brbs ",
            "xbrb ",
            "BRB ",
            "`x brb ",
            "```\nbrb ",
            " ",
            "",
        ] {
            assert_eq!(typed(text), text);
        }
    }

    #[test]
    fn a_shortcut_typed_again_takes_the_place_of_the_old_one() {
        let shortcuts = with(&["a = one", "a = two"]);
        assert_eq!(shortcuts, with(&["a = two"]));
        assert_eq!(shortcuts.rows().len(), 2);
    }

    #[test]
    fn what_is_no_shortcut_is_not_kept() {
        let long = format!("{} = x", "a".repeat(MAX_SHORT.saturating_add(1)));
        let shortcuts = with(&["", "alone", "= text", "two words = text", "a = ", &long]);
        assert_eq!(shortcuts, TextShortcuts::default());
    }

    #[test]
    fn a_full_page_takes_no_more_until_one_is_removed() {
        let all: Vec<String> = (0..40).map(|at| format!("s{at:02} = {at}")).collect();
        let mut shortcuts = with(&all.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(shortcuts.texts.len(), ROWS.len());
        assert_eq!(
            shortcuts.apply("0", &Edit::Action(REMOVE)),
            Applied::Changed
        );
        assert!(!shortcuts.texts.contains_key("s00"));
        assert_eq!(
            shortcuts.apply("29", &Edit::Action(REMOVE)),
            Applied::NotMine
        );
    }

    #[test]
    fn what_a_shortcut_stands_for_is_not_in_logs() {
        assert!(!format!("{:?}", with(&["pw = secret"])).contains("secret"));
    }
}
