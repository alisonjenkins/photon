//! The emoji picker's data (spec 017 T019), served through `EmojiApi`.
//!
//! What a search finds, every emoji by category, and the emoji reacted with most recently,
//! kept between launches in a file the wiring names ([`crate::Core::with_recent_emoji_file`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use emojis::{Emoji, Group, SkinTone};
use photon_api::emoji::QUICK_REACTIONS;
use photon_api::emoji::QuickReactions;
use photon_api::emoji::{EmojiCell, EmojiRun, EmojiSection, EmojiVm};

use crate::recent_emoji;

/// The longest text a reaction may be, in characters: a chip under a message holds it.
pub const TEXT_REACTION_CHARS: usize = 40;

/// How many recent emoji the picker keeps: two rows of ten.
pub const KEPT: usize = 20;

/// The section of Unicode's category `group`.
#[must_use]
pub const fn section_of(group: Group) -> EmojiSection {
    match group {
        Group::SmileysAndEmotion => EmojiSection::Smileys,
        Group::PeopleAndBody => EmojiSection::People,
        Group::AnimalsAndNature => EmojiSection::Animals,
        Group::FoodAndDrink => EmojiSection::Food,
        Group::TravelAndPlaces => EmojiSection::Travel,
        Group::Activities => EmojiSection::Activities,
        Group::Objects => EmojiSection::Objects,
        Group::Symbols => EmojiSection::Symbols,
        Group::Flags => EmojiSection::Flags,
    }
}

/// `emoji` in skin tone `tone`, when it comes in several and names none itself.
#[must_use]
pub fn toned(emoji: &'static Emoji, tone: SkinTone) -> &'static Emoji {
    if emoji.skin_tone() == Some(SkinTone::Default) {
        emoji.with_skin_tone(tone).unwrap_or(emoji)
    } else {
        emoji
    }
}

/// `emoji` as the picker offers it: in `tone`, under the name every tone of it shares.
fn cell(emoji: &'static Emoji, tone: SkinTone) -> EmojiCell {
    EmojiCell {
        glyph: toned(emoji, tone).as_str(),
        name: emoji.name(),
        shortcode: emoji.shortcode(),
        category: section_of(emoji.group()),
    }
}

/// Every emoji whose name or shortcodes hold each word of `query`, best first.
///
/// Those with a word that starts with the query's first word come first, both halves in
/// Unicode's order. An empty query is every emoji; an emoji typed as the query is that emoji.
/// Skin-tone variants are left out.
#[must_use]
pub fn search(query: &str) -> Vec<&'static Emoji> {
    if let Some(emoji) = emojis::get(query.trim()) {
        return vec![emoji];
    }
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.trim_matches(':').to_lowercase())
        .filter(|term| !term.is_empty())
        .collect();
    let Some(first) = terms.first() else {
        return emojis::iter().collect();
    };
    let mut found: Vec<(bool, &'static Emoji)> = emojis::iter()
        .filter_map(|emoji| {
            let name = emoji.name().to_lowercase();
            let words = || {
                name.split(|c: char| !c.is_alphanumeric())
                    .chain(emoji.shortcodes())
                    .filter(|word| !word.is_empty())
            };
            let holds = |term: &String| {
                name.contains(term.as_str())
                    || emoji.shortcodes().any(|code| code.contains(term.as_str()))
            };
            terms.iter().all(holds).then(|| {
                let starts = words().any(|word| word.starts_with(first.as_str()));
                (starts, emoji)
            })
        })
        .collect();
    found.sort_by_key(|(starts, _)| !starts);
    found.into_iter().map(|(_, emoji)| emoji).collect()
}

/// The `recent` emoji, then every emoji by category in Unicode's order, each in `tone`.
#[must_use]
pub fn browse(recent: &[&'static Emoji], tone: SkinTone) -> EmojiVm {
    let cell = |emoji| cell(emoji, tone);
    let mut results: Vec<EmojiCell> = recent.iter().copied().map(cell).collect();
    let mut runs = vec![EmojiRun {
        section: EmojiSection::Recent,
        start: 0,
        len: recent.len(),
    }];
    for group in Group::iter() {
        let start = results.len();
        results.extend(group.emojis().map(cell));
        runs.push(EmojiRun {
            section: section_of(group),
            start,
            len: results.len().saturating_sub(start),
        });
    }
    EmojiVm {
        results: results.into(),
        runs: runs.into(),
        text: None,
    }
}

/// The reaction that `query` itself makes: its words with one space between them. `None` when
/// it has none or too many letters.
fn text_reaction(query: &str) -> Option<Arc<str>> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let text = words.join(" ");
    let fits = !text.is_empty() && text.chars().count() <= TEXT_REACTION_CHARS;
    fits.then(|| text.into())
}

/// What the picker lists for `query` in `tone`, with `recent` first when the query is blank.
#[must_use]
pub fn listed(query: &str, recent: &[&'static Emoji], tone: SkinTone) -> EmojiVm {
    if query.trim().is_empty() {
        return browse(recent, tone);
    }
    let results: Vec<EmojiCell> = search(query)
        .into_iter()
        .map(|emoji| cell(emoji, tone))
        .collect();
    let runs = [EmojiRun {
        section: EmojiSection::Matches,
        start: 0,
        len: results.len(),
    }];
    EmojiVm {
        results: results.into(),
        runs: runs.into(),
        text: text_reaction(query),
    }
}

/// The reactions to offer at one press in `tone`, with `recent` the emoji used last, newest
/// first.
///
/// The newest are in it, then the usual ones while there is room. A usual one keeps its own
/// place, and the others fill the places left in Unicode's order, so using one that is there
/// already moves none of them under the pointer.
#[must_use]
pub fn quick(recent: &[&'static Emoji], tone: SkinTone) -> QuickReactions {
    let mut chosen: Vec<&'static str> = Vec::with_capacity(QUICK_REACTIONS.len());
    for glyph in recent
        .iter()
        .map(|emoji| emoji.as_str())
        .chain(QUICK_REACTIONS)
    {
        if chosen.len() < QUICK_REACTIONS.len() && !chosen.contains(&glyph) {
            chosen.push(glyph);
        }
    }
    let mut others: Vec<&'static Emoji> = chosen
        .iter()
        .filter(|glyph| !QUICK_REACTIONS.contains(glyph))
        .filter_map(|glyph| emojis::get(glyph))
        .collect();
    others.sort_unstable();
    let mut others = others.into_iter().map(Emoji::as_str);
    QUICK_REACTIONS.map(|usual| {
        let glyph = if chosen.contains(&usual) {
            usual
        } else {
            others.next().unwrap_or(usual)
        };
        emojis::get(glyph).map_or(glyph, |emoji| toned(emoji, tone).as_str())
    })
}

/// The recent emoji, and the file they are kept in.
#[derive(Debug, Default)]
pub struct EmojiShared {
    recent: Mutex<Vec<String>>,
    file: Option<PathBuf>,
}

impl EmojiShared {
    /// Recent emoji kept in `file`, read from it now; none when it is missing or unreadable.
    #[must_use]
    pub fn in_file(file: PathBuf) -> Self {
        let recent = match crate::runtime::read_session_meta(&file) {
            Ok(Some(bytes)) => {
                recent_emoji::parse(&bytes, |glyph| emojis::get(glyph).is_some(), KEPT)
            }
            Ok(None) => Vec::new(),
            Err(error) => {
                tracing::warn!(%error, "could not read the recent emoji");
                Vec::new()
            }
        };
        Self {
            recent: Mutex::new(recent),
            file: Some(file),
        }
    }

    /// The recent emoji that are still emoji, newest first.
    fn recent(&self) -> Vec<&'static Emoji> {
        self.recent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|glyph| emojis::get(glyph))
            .collect()
    }

    #[must_use]
    pub fn listed(&self, query: &str, tone: SkinTone) -> EmojiVm {
        listed(query, &self.recent(), tone)
    }

    /// The reactions to offer at one press.
    #[must_use]
    pub fn quick(&self, tone: SkinTone) -> QuickReactions {
        quick(&self.recent(), tone)
    }

    /// `glyph` was reacted with: first among the recent, and saved.
    ///
    /// It is kept without its skin tone, so one emoji is there once and follows the tone chosen
    /// later.
    pub fn used(&self, glyph: &str) {
        let Some(emoji) = emojis::get(glyph) else {
            return;
        };
        let glyph = emoji
            .with_skin_tone(SkinTone::Default)
            .unwrap_or(emoji)
            .as_str();
        let json = {
            let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
            recent_emoji::remember(&mut recent, glyph, KEPT);
            recent_emoji::serialize(&recent)
        };
        let Some(file) = &self.file else {
            return;
        };
        match crate::runtime::write_session_meta(file, &json) {
            Ok(()) => tracing::debug!("saved recent emoji"),
            Err(error) => tracing::warn!(%error, "could not save the recent emoji"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, clippy::expect_used)]

    use super::*;

    fn glyphs(query: &str) -> Vec<&'static str> {
        search(query).into_iter().map(Emoji::as_str).collect()
    }

    #[test]
    fn a_word_of_the_name_starting_with_the_query_ranks_first_even_without_a_shortcode() {
        // "ear of corn" (shortcode "corn") starts a word with "ear"; "bear" only holds it.
        let found = glyphs("ear");
        let corn = found.iter().position(|g| *g == "🌽").expect("corn found");
        let bear = found.iter().position(|g| *g == "🐻").expect("bear found");
        assert!(corn < bear, "corn {corn} should come before bear {bear}");
    }

    #[test]
    fn an_empty_search_is_every_emoji_without_skin_tones() {
        let all = search("  ");
        assert_eq!(all.len(), emojis::iter().count());
        assert!(all.len() > 1500, "only {} emoji", all.len());
        assert_eq!(all.first().map(|emoji| emoji.as_str()), Some("😀"));
    }

    #[test]
    fn a_search_matches_names_and_shortcodes_with_word_starts_first() {
        let hearts = glyphs("heart");
        assert!(hearts.contains(&"❤️"), "{hearts:?}");
        assert!(hearts.contains(&"💔"), "{hearts:?}");
        assert!(glyphs(":thumbsup:").contains(&"👍"));
        assert!(glyphs("THUMBS up").contains(&"👍"));
        let faces = glyphs("smil");
        assert!(faces.contains(&"😀") || faces.contains(&"😊"), "{faces:?}");
        let cat = search("cat");
        let first_late = cat
            .iter()
            .position(|emoji| {
                !emoji
                    .name()
                    .split(|c: char| !c.is_alphanumeric())
                    .chain(emoji.shortcodes())
                    .any(|word| word.to_lowercase().starts_with("cat"))
            })
            .unwrap_or(cat.len());
        assert!(
            cat.iter().skip(first_late).all(|emoji| !emoji
                .name()
                .split(|c: char| !c.is_alphanumeric())
                .chain(emoji.shortcodes())
                .any(|word| word.to_lowercase().starts_with("cat"))),
            "word-start matches come first"
        );
        assert!(glyphs("no such emoji anywhere").is_empty());
    }

    fn glyphs_of(vm: &EmojiVm) -> Vec<&'static str> {
        vm.results.iter().map(|cell| cell.glyph).collect()
    }

    #[test]
    fn a_blank_query_lists_the_recent_then_every_category_in_order() {
        let rocket = emojis::get("🚀").expect("a rocket");
        let vm = listed(" ", &[rocket], SkinTone::Default);

        assert_eq!(vm.results.len(), emojis::iter().count() + 1);
        assert_eq!(vm.results[0].glyph, "🚀");
        assert_eq!(vm.results[0].category, EmojiSection::Travel);
        let sections: Vec<_> = vm.runs.iter().map(|run| run.section).collect();
        assert_eq!(sections, EmojiSection::TABS);
        assert_eq!(vm.runs[0].len, 1);
        assert_eq!(vm.runs[1].start, 1);
        assert_eq!(vm.results[1].glyph, "😀");
        let covered: usize = vm.runs.iter().map(|run| run.len).sum();
        assert_eq!(covered, vm.results.len());
        let food = vm.runs.iter().find(|run| run.section == EmojiSection::Food).expect("food");
        assert!(
            vm.results[food.start..food.start + food.len]
                .iter()
                .all(|cell| cell.category == EmojiSection::Food)
        );
    }

    #[test]
    fn an_emoji_typed_as_the_search_is_that_emoji() {
        assert_eq!(glyphs("🎉"), ["🎉"]);
    }

    #[test]
    fn every_tab_icon_is_an_emoji() {
        for section in EmojiSection::TABS {
            assert!(emojis::get(section.icon()).is_some(), "{section:?}");
        }
    }

    #[test]
    fn a_query_lists_its_matches_as_one_run() {
        let vm = listed("rocket", &[], SkinTone::Default);
        assert_eq!(glyphs_of(&vm), ["🚀"]);
        assert_eq!(
            *vm.runs,
            [EmojiRun {
                section: EmojiSection::Matches,
                start: 0,
                len: 1
            }]
        );
        assert_eq!(vm.results[0].name, "rocket");
        assert_eq!(vm.results[0].shortcode, Some("rocket"));
    }

    #[test]
    fn a_used_emoji_comes_first_and_a_stranger_is_ignored() {
        let shared = EmojiShared::default();
        shared.used("👍");
        shared.used("🚀");
        shared.used("not an emoji");
        shared.used("👍");

        let vm = shared.listed("", SkinTone::Default);
        assert_eq!(vm.runs[0].len, 2);
        assert_eq!(glyphs_of(&vm)[..2], ["👍", "🚀"]);
    }

    #[test]
    fn a_tone_is_given_to_what_has_one_and_keeps_the_name() {
        let vm = listed("thumbsup", &[], SkinTone::Medium);
        assert_eq!(glyphs_of(&vm), ["👍🏽"]);
        assert_eq!(vm.results[0].shortcode, Some("+1"));
        assert_eq!(glyphs_of(&listed("rocket", &[], SkinTone::Medium)), ["🚀"]);
        // Both people of a pair get the one tone.
        assert_eq!(glyphs_of(&listed("handshake", &[], SkinTone::Dark))[..1], ["🤝🏿"]);
        let all = listed("", &[], SkinTone::Dark);
        assert_eq!(all.results.len(), emojis::iter().count());
    }

    #[test]
    fn an_emoji_typed_in_a_tone_keeps_it() {
        assert_eq!(glyphs_of(&listed("👍🏿", &[], SkinTone::Light)), ["👍🏿"]);
    }

    #[test]
    fn a_recent_emoji_is_there_once_and_follows_the_tone() {
        let shared = EmojiShared::default();
        shared.used("👍🏽");
        shared.used("👍");
        let vm = shared.listed("", SkinTone::Dark);
        assert_eq!(vm.runs[0].len, 1);
        assert_eq!(vm.results[0].glyph, "👍🏿");
    }

    #[test]
    fn the_quick_reactions_are_the_usual_ones_until_others_are_used() {
        let shared = EmojiShared::default();
        assert_eq!(shared.quick(SkinTone::Default), QUICK_REACTIONS);
        shared.used("😂");
        assert_eq!(shared.quick(SkinTone::Default), QUICK_REACTIONS, "using one of them moved it");
    }

    #[test]
    fn a_used_emoji_takes_the_place_of_a_usual_one_that_was_not_used() {
        let shared = EmojiShared::default();
        shared.used("🎉");
        shared.used("🚀");
        assert_eq!(shared.quick(SkinTone::Default), ["👍", "❤️", "😂", "😮", "🚀", "🎉"]);
        shared.used("👀");
        let both = shared.quick(SkinTone::Default);
        assert_eq!(both, ["👍", "❤️", "😂", "👀", "🚀", "🎉"]);
        // Using either again changes which is newest, and moves neither.
        shared.used("🚀");
        assert_eq!(shared.quick(SkinTone::Default), both);
    }

    #[test]
    fn the_quick_reactions_follow_the_tone() {
        let shared = EmojiShared::default();
        shared.used("🙏🏿");
        assert_eq!(
            shared.quick(SkinTone::Medium),
            ["👍🏽", "❤️", "😂", "😮", "😢", "🙏🏽"]
        );
    }

    #[test]
    fn six_newer_ones_take_every_place() {
        let shared = EmojiShared::default();
        shared.used("🦑");
        for glyph in ["🚀", "👀", "🙏", "🔥", "✅", "💯"] {
            shared.used(glyph);
        }
        let quick = shared.quick(SkinTone::Default);
        assert!(!quick.contains(&"🦑"), "the oldest stayed: {quick:?}");
        for glyph in ["🚀", "👀", "🙏", "🔥", "✅", "💯"] {
            assert!(quick.contains(&glyph), "{glyph} is missing: {quick:?}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_recent_emoji_are_kept_in_their_file_between_launches() {
        let dir = std::env::temp_dir().join(format!("photon-emoji-{}", std::process::id()));
        let file = dir.join("recent_emoji.json");
        let _ = std::fs::remove_file(&file);

        EmojiShared::in_file(file.clone()).used("🚀");
        let again = EmojiShared::in_file(file.clone());

        assert_eq!(glyphs_of(&again.listed("", SkinTone::Default))[..1], ["🚀"]);
        let _ = std::fs::remove_file(&file);
    }
}
