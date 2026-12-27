//! Emoji typed by name, such as `:arrow_up:` (spec 021 M15), served through `EmojiApi`.
//!
//! A `:` that starts a word, followed by what is typed up to the caret, names an emoji. Two
//! letters in, the emoji that match are offered; the closing `:` puts in the one it names.
//!
//! A name matches however it is written: `:arrow-up:`, `:Arrow_Up:` and `:arrow_up:` are one.
//! An emoji answers to each of its shortcodes and to its Unicode name, so `:thinking:` and
//! `:thinking_face:` both work. Times (`10:30`), addresses (`https://`) and code between
//! backticks are left as typed.
//!
//! The text is the user's message, so nothing here logs it.

use std::sync::Arc;

use emojis::Emoji;
use emojis::SkinTone;
use photon_api::emoji::{EmojiPick, EmojiSuggestion, EmojiSuggestions, SUGGESTED_EMOJI, Suggested};

use crate::emoji::toned;
use crate::image_packs::Offered;

/// How many letters after the `:` open the list, so `:)` and `:D` do not.
const MIN_LETTERS: usize = 2;

/// The longest name looked up: past this, the `:` did not start one.
const MAX_NAME: usize = 64;

/// The emoji offered while `:name` is typed with the caret at byte `caret` of `text`.
///
/// `None` when no name is being typed there or nothing matches it. Each is in skin tone `tone`, and
/// those of `custom` are offered among them.
#[must_use]
pub fn suggest(
    text: &str,
    caret: usize,
    tone: SkinTone,
    custom: &[Offered],
) -> Option<EmojiSuggestions> {
    let head = text.get(..caret)?;
    let tail = text.get(caret..)?;
    // Within a word already written, a pick would leave its end behind.
    if tail.chars().next().is_some_and(is_name_char) {
        return None;
    }
    let (start, name) = open_name(head)?;
    if name.chars().count() < MIN_LETTERS {
        return None;
    }
    let results = matching(&folded(name), tone, custom);
    (!results.is_empty()).then(|| EmojiSuggestions {
        start,
        end: caret,
        spaced: tail.chars().next().is_some_and(char::is_whitespace),
        unencrypted: false,
        results: results.into(),
    })
}

/// Whether a `:`, with or without a name after it, is being typed with the caret at byte
/// `caret` of `text`.
#[must_use]
pub fn is_typing(text: &str, caret: usize) -> bool {
    let Some(head) = text.get(..caret) else {
        return false;
    };
    let bare = head.strip_suffix(':');
    bare.is_some_and(|before| starts_word(before) && !in_code(before)) || open_name(head).is_some()
}

/// The emoji to put over `:name:` when the `:` just typed before byte `caret` of `text` closes
/// a name, in skin tone `tone`; `None` when it closes none.
#[must_use]
pub fn finish(text: &str, caret: usize, tone: SkinTone) -> Option<EmojiPick> {
    let (start, name) = open_name(text.get(..caret)?.strip_suffix(':')?)?;
    let emoji = named(name)?;
    Some(EmojiPick {
        start,
        end: caret,
        text: toned(emoji, tone).as_str().to_owned(),
        custom: None,
    })
}

/// A character a name is typed with.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '+')
}

/// The name being typed at the end of `head`: where its `:` is, and what follows it.
fn open_name(head: &str) -> Option<(usize, &str)> {
    let (before, name) = head.rsplit_once(':')?;
    if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(is_name_char) {
        return None;
    }
    (starts_word(before) && !in_code(before)).then_some((before.len(), name))
}

/// A `:` after `before` starts a word: nothing, a space, an opening bracket or quote, or an
/// emoji comes before it.
fn starts_word(before: &str) -> bool {
    before.chars().next_back().is_none_or(|c| {
        c.is_whitespace()
            || matches!(c, '(' | '[' | '{' | '"' | '\'' | '*' | '_' | '~')
            || !(c.is_ascii() || c.is_alphanumeric())
    })
}

/// `before` ends inside a fenced block, or a `code` span that its line opened.
#[must_use]
pub fn in_code(before: &str) -> bool {
    let fenced = before.matches("```").count() % 2 == 1;
    let last = before.rsplit("```").next().unwrap_or_default();
    let line = last.rsplit('\n').next().unwrap_or_default();
    fenced || line.matches('`').count() % 2 == 1
}

/// `name` as names are compared: lower case, with `_` between its words.
fn folded(name: &str) -> String {
    let mut folded = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_alphanumeric() || c == '+' {
            folded.extend(c.to_lowercase());
        } else if !folded.is_empty() && !folded.ends_with('_') {
            folded.push('_');
        }
    }
    folded.truncate(folded.trim_end_matches('_').len());
    folded
}

/// The emoji called `name`: by shortcode as written, then however it is written, then by its
/// Unicode name.
fn named(name: &str) -> Option<&'static Emoji> {
    // As written first: folding `-1` would lose what tells it from `1`.
    if let Some(emoji) = emojis::get_by_shortcode(&name.to_lowercase()) {
        return Some(emoji);
    }
    let wanted = folded(name);
    if wanted.is_empty() || name.starts_with(['-', '+']) {
        return None;
    }
    emojis::iter()
        .find(|emoji| emoji.shortcodes().any(|code| folded(code) == wanted))
        .or_else(|| emojis::iter().find(|emoji| folded(emoji.name()) == wanted))
}

/// The Unicode name of `emoji` as a name to type, unless that is another emoji's shortcode: 🐈
/// is a "cat", but `:cat:` is 🐱.
fn unicode_name(emoji: &'static Emoji) -> Option<String> {
    let name = folded(emoji.name());
    emojis::get_by_shortcode(&name)
        .is_none_or(|owner| owner == emoji)
        .then_some(name)
}

/// How well a name matches what is typed; the first is best.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Match {
    Whole,
    Start,
    WordStart,
    Inside,
}

fn match_of(name: &str, typed: &str) -> Option<Match> {
    if name == typed {
        Some(Match::Whole)
    } else if name.starts_with(typed) {
        Some(Match::Start)
    } else if name
        .match_indices(typed)
        .any(|(at, _)| name.get(..at).is_some_and(|before| before.ends_with('_')))
    {
        Some(Match::WordStart)
    } else if name.contains(typed) {
        Some(Match::Inside)
    } else {
        None
    }
}

/// The emoji whose names hold `typed` (folded), best first, at most [`SUGGESTED_EMOJI`], each
/// under the name that matched best. A shortcode beats a Unicode name that matches as well;
/// then the shorter name comes first, then a custom one, then Unicode's order.
fn matching(typed: &str, tone: SkinTone, custom: &[Offered]) -> Vec<EmojiSuggestion> {
    if typed.is_empty() {
        return Vec::new();
    }
    let own = custom.iter().filter(|offered| offered.uses.emoji);
    let own = own.filter_map(|offered| {
        let compared = folded(&offered.emoji.name);
        let rank = (match_of(&compared, typed)?, false, compared.len());
        let shows = Suggested::Custom {
            emoji: offered.emoji.clone(),
            pack: Arc::clone(&offered.pack),
        };
        Some((rank, offered.emoji.name.to_string(), shows))
    });
    let usual = emojis::iter()
        .filter_map(|emoji| {
            emoji
                .shortcodes()
                .map(|code| (folded(code), code.to_owned(), false))
                .chain(unicode_name(emoji).map(|name| (name.clone(), name, true)))
                .filter_map(|(compared, shown, unicode)| {
                    let rank = (match_of(&compared, typed)?, unicode, compared.len());
                    Some((rank, shown))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(rank, shortcode)| {
                    (rank, shortcode, Suggested::Glyph(toned(emoji, tone).as_str()))
                })
        });
    let mut found: Vec<_> = own.chain(usual).collect();
    // Stable, so ties stay in this order.
    found.sort_by_key(|(rank, _, _)| *rank);
    found
        .into_iter()
        .take(SUGGESTED_EMOJI)
        .map(|(_, shortcode, shows)| EmojiSuggestion { shows, shortcode })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn finish(text: &str, caret: usize) -> Option<EmojiPick> {
        super::finish(text, caret, SkinTone::Default)
    }

    const fn glyph(found: &EmojiSuggestion) -> &'static str {
        match found.shows {
            Suggested::Glyph(glyph) => glyph,
            Suggested::Custom { .. } => "custom",
        }
    }

    fn suggest(text: &str, caret: usize) -> Option<EmojiSuggestions> {
        super::suggest(text, caret, SkinTone::Default, &[])
    }

    /// What closing the name at the end of `text` leaves.
    fn finished(text: &str) -> String {
        let mut text = text.to_owned();
        if let Some(pick) = finish(&text, text.len()) {
            text.replace_range(pick.start..pick.end, &pick.text);
        }
        text
    }

    fn offered(text: &str) -> Vec<(&'static str, String)> {
        suggest(text, text.len())
            .map(|list| {
                list.results
                    .iter()
                    .map(|found| (glyph(found), found.shortcode.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_closed_name_becomes_its_emoji_however_it_is_written() {
        for (typed, wanted) in [
            ("x ray :arrow-up:", "x ray ⬆️"),
            ("x ray :arrow_up:", "x ray ⬆️"),
            (":Arrow_Up:", "⬆️"),
            (":rocket:", "🚀"),
            (":+1:", "👍"),
            (":-1:", "👎"),
            (":thumbsup:", "👍"),
            (":100:", "💯"),
            (":thinking:", "🤔"),
            (":thinking_face:", "🤔"),
            ("(:tada:", "(🎉"),
            ("🚀:tada:", "🚀🎉"),
            ("one\n:tada:", "one\n🎉"),
        ] {
            assert_eq!(finished(typed), wanted, "{typed}");
        }
    }

    #[test]
    fn what_is_not_a_name_is_left_as_typed() {
        for typed in [
            ":no_such_emoji:",
            "::",
            ":",
            ":+:",
            ":--:",
            ":+tada:",
            "10:100:",
            "std::rocket:",
            "https://example.org/:tada:",
            ":ta da:",
            "`:tada:",
            "```\nlet x = :tada:",
        ] {
            assert_eq!(finished(typed), typed, "{typed}");
        }
        assert_eq!(finished("`code` :tada:"), "`code` 🎉");
        assert_eq!(finished("```\ncode\n```\n:tada:"), "```\ncode\n```\n🎉");
        assert_eq!(finished("a stray ` above\n:tada:"), "a stray ` above\n🎉");
    }

    #[test]
    fn only_a_colon_just_before_the_caret_closes_a_name() {
        assert_eq!(finish(":tada", 5), None);
        assert_eq!(finish(":tada: x", 8), None);
        let pick = finish("a :tada: b", 8).expect("closed before the caret");
        assert_eq!((pick.start, pick.end), (2, 8));
        assert_eq!(finish("é", 1), None, "a caret inside a character");
        assert_eq!(finish(":tada:", 99), None, "a caret past the end");
    }

    #[test]
    fn two_letters_open_the_list_and_smileys_do_not() {
        assert!(!offered("hi :ta").is_empty());
        for typed in [
            ":", ":t", ":)", ":D", ":-)", "at 10:30", "hi :ta ", "`:ta", ":zzqx",
        ] {
            assert_eq!(offered(typed), [], "{typed}");
        }
    }

    #[test]
    fn the_named_emoji_leads_then_names_that_start_with_it() {
        let first = |typed: &str| offered(typed).into_iter().next().expect("a match");
        assert_eq!(first(":heart"), ("❤️", "heart".to_owned()));
        assert_eq!(first(":arrow-up"), ("⬆️", "arrow_up".to_owned()));
        assert_eq!(first(":thumbsu"), ("👍", "thumbsup".to_owned()));
        assert_eq!(first(":+1"), ("👍", "+1".to_owned()));
        assert_eq!(first(":thinking_f"), ("🤔", "thinking_face".to_owned()));

        let ranks: Vec<_> = offered(":cat")
            .iter()
            .map(|(_, code)| match_of(code, "cat").expect("holds what is typed"))
            .collect();
        assert!(ranks.is_sorted(), "a worse match came before a better one");
    }

    #[test]
    fn the_list_is_short_and_offers_an_emoji_once() {
        let found = offered(":face");
        assert_eq!(found.len(), SUGGESTED_EMOJI);
        let distinct: std::collections::HashSet<_> = found.iter().map(|(glyph, _)| glyph).collect();
        assert_eq!(distinct.len(), found.len());
    }

    #[test]
    fn every_offered_name_closes_to_the_emoji_it_is_beside() {
        for typed in [":smi", ":arrow", ":face", ":flag", ":cat"] {
            for (glyph, code) in offered(typed) {
                assert_eq!(finished(&format!(":{code}:")), glyph, ":{code}:");
            }
        }
    }

    #[test]
    fn a_pick_goes_over_the_name_with_one_space_after_it() {
        let end = suggest("go :rocke", 9).expect("a list");
        let pick = end.pick(0).expect("a first row");
        assert_eq!((pick.start, pick.end, pick.text.as_str()), (3, 9, "🚀 "));
        let middle = suggest("go :rocke now", 9).expect("a list");
        assert_eq!(middle.pick(0).expect("a first row").text, "🚀");
        assert_eq!(end.pick(99), None);
    }

    #[test]
    fn a_caret_inside_a_written_word_offers_nothing() {
        assert_eq!(suggest(":rocket", 4), None);
        assert_eq!(suggest("é", 1), None);
    }

    #[test]
    fn a_name_gives_its_emoji_in_the_tone_chosen() {
        let closed = super::finish(":wave:", 6, SkinTone::Dark).expect("a name");
        assert_eq!(closed.text, "👋🏿");
        let offered = super::suggest(":wave", 5, SkinTone::Dark, &[]).expect("a list");
        assert_eq!(offered.results.first().map(glyph), Some("👋🏿"));
        let rocket = super::finish(":rocket:", 8, SkinTone::Dark).expect("a name");
        assert_eq!(rocket.text, "🚀");
    }
}
