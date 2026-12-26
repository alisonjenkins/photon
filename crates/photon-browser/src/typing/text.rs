//! What to tell the app when the hidden field's text changes, as presses of the back key and
//! typed letters.

use unicode_segmentation::UnicodeSegmentation as _;

/// What the hidden field holds between two changes. A keyboard on the screen tells of its back
/// key only by what is gone from the field, so there must be something to take.
pub const KEPT: &str = "\u{200b}";

/// First `erase` presses of the back key, then `typed`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub erase: usize,
    pub typed: String,
}

/// What was done to a field that held [`KEPT`] and now holds `value`.
#[must_use]
pub fn changed(value: &str) -> Change {
    value.strip_prefix(KEPT).map_or_else(
        || Change {
            erase: 1,
            typed: value.to_owned(),
        },
        |typed| Change {
            erase: 0,
            typed: typed.to_owned(),
        },
    )
}

/// A word that is still being put together, as with accents, in Japanese, and with most
/// keyboards on a phone's screen. The app is shown it all along.
#[derive(Default)]
pub struct Composing {
    /// The part of the word that the app holds.
    shown: String,
}

impl Composing {
    /// The word is `text` for now.
    pub fn update(&mut self, text: &str) -> Change {
        self.show(single(text))
    }

    /// The word is `text` for good, and the next one starts afresh.
    pub fn finish(&mut self, text: &str) -> Change {
        let change = self.show(text);
        self.shown.clear();
        change
    }

    fn show(&mut self, text: &str) -> Change {
        let same: usize = self
            .shown
            .chars()
            .zip(text.chars())
            .take_while(|(shown, now)| shown == now)
            .map(|(letter, _)| letter.len_utf8())
            .sum();
        let change = Change {
            erase: self.shown.get(same..).unwrap_or_default().chars().count(),
            typed: text.get(same..).unwrap_or_default().to_owned(),
        };
        text.clone_into(&mut self.shown);
        change
    }
}

/// The start of `text` in which each letter is one character. The back key takes one letter in
/// some fields and one character in others, so any other letter waits for the finished word.
fn single(text: &str) -> &str {
    let end = text
        .grapheme_indices(true)
        .find(|(_, letter)| letter.chars().nth(1).is_some())
        .map_or(text.len(), |(at, _)| at);
    text.get(..end).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(erase: usize, typed: &str) -> Change {
        Change {
            erase,
            typed: typed.to_owned(),
        }
    }

    #[test]
    fn what_comes_after_the_kept_text_was_typed() {
        assert_eq!(changed("\u{200b}hello"), change(0, "hello"));
        assert_eq!(changed(KEPT), Change::default());
    }

    #[test]
    fn the_kept_text_gone_is_the_back_key() {
        assert_eq!(changed(""), change(1, ""));
        assert_eq!(changed("x"), change(1, "x"));
    }

    #[test]
    fn a_word_is_shown_while_it_grows_and_not_typed_again_at_its_end() {
        let mut word = Composing::default();
        assert_eq!(word.update("h"), change(0, "h"));
        assert_eq!(word.update("he"), change(0, "e"));
        assert_eq!(word.finish("he"), Change::default());
        assert_eq!(word.update("h"), change(0, "h"), "the next word");
    }

    #[test]
    fn a_corrected_word_takes_back_only_what_differs() {
        let mut word = Composing::default();
        let _ = word.update("teh");
        assert_eq!(word.finish("the "), change(2, "he "));
        let _ = word.update("に");
        assert_eq!(word.update("にほ"), change(0, "ほ"));
        assert_eq!(word.finish("日本"), change(2, "日本"));
    }

    #[test]
    fn a_word_given_up_is_taken_back() {
        let mut word = Composing::default();
        let _ = word.update("ab");
        assert_eq!(word.finish(""), change(2, ""));
    }

    #[test]
    fn a_letter_of_several_characters_waits_for_the_finished_word() {
        let mut word = Composing::default();
        assert_eq!(word.update("ae"), change(0, "ae"));
        assert_eq!(word.update("ae\u{301}b"), change(1, ""));
        assert_eq!(word.finish("ae\u{301}b"), change(0, "e\u{301}b"));
    }
}
