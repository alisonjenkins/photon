//! The emoji reacted with most recently, newest first, kept between launches.
//!
//! The list is plain strings so the core needs no emoji table: the frontend says which strings
//! are emoji and how many to keep, which depends on its picker's grid.

/// Puts `glyph` first in `recent`, dropping an older copy of it and anything past `kept`.
pub fn remember(recent: &mut Vec<String>, glyph: &str, kept: usize) {
    recent.retain(|old| old != glyph);
    recent.insert(0, glyph.to_owned());
    recent.truncate(kept);
}

/// The recent emoji saved in `bytes`, newest first, keeping only those `is_emoji` accepts;
/// nothing when `bytes` cannot be read.
#[must_use]
pub fn parse(bytes: &[u8], is_emoji: impl Fn(&str) -> bool, kept: usize) -> Vec<String> {
    match serde_json::from_slice::<Vec<String>>(bytes) {
        Ok(glyphs) => {
            let mut recent = Vec::new();
            for glyph in glyphs.iter().rev().filter(|glyph| is_emoji(glyph)) {
                remember(&mut recent, glyph, kept);
            }
            recent
        }
        Err(error) => {
            tracing::warn!(%error, "recent emoji unreadable; starting afresh");
            Vec::new()
        }
    }
}

/// The bytes to save for `recent`.
#[must_use]
pub fn serialize(recent: &[String]) -> Vec<u8> {
    serde_json::to_vec(recent).unwrap_or_else(|error| {
        tracing::warn!(%error, "recent emoji not serialisable; saving none");
        b"[]".to_vec()
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

    use super::*;

    const KEPT: usize = 4;

    #[test]
    fn the_newest_comes_first_once_and_the_oldest_drop_off() {
        let mut recent = Vec::new();
        for n in 0..KEPT {
            remember(&mut recent, &n.to_string(), KEPT);
        }
        remember(&mut recent, "a", KEPT);
        remember(&mut recent, "b", KEPT);
        remember(&mut recent, "a", KEPT);
        assert_eq!(recent.len(), KEPT);
        assert_eq!(&recent[..2], ["a", "b"]);
        assert_eq!(recent.iter().filter(|glyph| *glyph == "a").count(), 1);
    }

    #[test]
    fn a_saved_list_reads_back_in_order_without_strangers() {
        let bytes = br#"["a", "stranger", "b"]"#;
        let recent = parse(bytes, |glyph| glyph != "stranger", KEPT);
        assert_eq!(recent, ["a", "b"]);
    }

    #[test]
    fn a_broken_file_reads_as_nothing() {
        assert!(parse(b"{ broken", |_| true, KEPT).is_empty());
    }

    #[test]
    fn a_long_saved_list_keeps_the_newest_few() {
        let bytes = br#"["a", "b", "c", "d", "e", "f"]"#;
        assert_eq!(parse(bytes, |_| true, 3), ["a", "b", "c"]);
    }

    #[test]
    fn saving_then_reading_gives_the_same_list() {
        let recent = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(parse(&serialize(&recent), |_| true, KEPT), recent);
    }
}
