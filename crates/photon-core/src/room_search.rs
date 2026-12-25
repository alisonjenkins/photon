//! Finding a room or a direct chat by typing part of its name, for the room switcher.

use std::collections::HashMap;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::rooms::{RoomKind, RoomRow};

/// A room a search found.
#[derive(Debug)]
pub struct FoundRoom<'a> {
    pub row: &'a RoomRow,
    /// The name of the first space listed that holds the room.
    pub space: Option<&'a Arc<str>>,
}

/// How well a room matches, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// The name is what was typed.
    Whole,
    /// The name starts with what was typed.
    Start,
    /// Every word typed starts a word of the name.
    WordStarts,
    /// Every word typed is somewhere in the name.
    Inside,
    /// Some of the words are only in the space's name.
    WithSpace,
}

/// The rooms and direct chats of `rows` that `query` finds, best first; ties go by
/// `place`, least first, then in list order. A blank query finds them all. A space is never found itself, but its name helps to
/// find its rooms, so "work general" is the General of Work. Nor is a room that was replaced.
pub fn found_rooms<'a, K: Ord>(
    rows: &'a [RoomRow],
    query: &str,
    place: impl Fn(&RoomRow) -> K,
) -> Vec<FoundRoom<'a>> {
    let spaces = space_names(rows);
    let query = query.trim().to_lowercase();
    let mut found: Vec<((Rank, K), FoundRoom<'a>)> = rows
        .iter()
        .filter(|row| !row.replaced && !matches!(row.kind, RoomKind::Space { .. }))
        .filter_map(|row| {
            let space = spaces.get(&row.id).copied();
            let rank = rank(&row.name, space.map(AsRef::as_ref), &query)?;
            Some(((rank, place(row)), FoundRoom { row, space }))
        })
        .collect();
    // Stable, so equal matches keep the list's order.
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    found.into_iter().map(|(_, room)| room).collect()
}

/// The name of the first space in `rows` that holds each room.
fn space_names(rows: &[RoomRow]) -> HashMap<&RoomId, &Arc<str>> {
    let mut names = HashMap::new();
    for row in rows.iter().filter(|row| !row.replaced) {
        if let RoomKind::Space { children } = &row.kind {
            for child in children.iter() {
                names.entry(child).or_insert(&row.name);
            }
        }
    }
    names
}

/// How well `query`, trimmed and in lower case, matches a room, or `None` when it does not.
fn rank(name: &str, space: Option<&str>, query: &str) -> Option<Rank> {
    let name = name.to_lowercase();
    let words = || query.split_whitespace();
    let starts_a_word = |typed: &str| {
        name.split(|c: char| !c.is_alphanumeric())
            .chain(name.split_whitespace())
            .any(|word| word.starts_with(typed))
    };
    if name == query {
        return Some(Rank::Whole);
    }
    if name.starts_with(query) {
        return Some(Rank::Start);
    }
    if words().all(starts_a_word) {
        return Some(Rank::WordStarts);
    }
    if words().all(|word| name.contains(word)) {
        return Some(Rank::Inside);
    }
    let space = space?.to_lowercase();
    words()
        .all(|word| name.contains(word) || space.contains(word))
        .then_some(Rank::WithSpace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(name: &str) -> RoomRow {
        RoomRow::new(RoomId::new(format!("!{name}")), name)
    }

    fn space(name: &str, children: &[&str]) -> RoomRow {
        let children = children
            .iter()
            .map(|child| RoomId::new(format!("!{child}")))
            .collect();
        RoomRow {
            kind: RoomKind::Space { children },
            ..room(name)
        }
    }

    fn found(rows: &[RoomRow], query: &str) -> Vec<String> {
        found_by(rows, query, |_| ())
    }

    fn found_by<K: Ord>(
        rows: &[RoomRow],
        query: &str,
        place: impl Fn(&RoomRow) -> K,
    ) -> Vec<String> {
        found_rooms(rows, query, place)
            .iter()
            .map(|found| found.row.name.to_string())
            .collect()
    }

    #[test]
    fn a_blank_query_lists_every_room_in_list_order_and_no_space() {
        let rows = [room("Music"), space("Work", &[]), room("Ana")];
        assert_eq!(found(&rows, ""), ["Music", "Ana"]);
        assert_eq!(found(&rows, "  "), ["Music", "Ana"]);
        assert!(found(&rows, "work").is_empty(), "a space is no room");
    }

    #[test]
    fn a_better_match_beats_a_better_place_and_an_equal_one_does_not() {
        let rows = [room("General chat"), room("Old general"), room("General news")];
        assert_eq!(
            found_by(&rows, "gen", |row| &*row.name == "General chat"),
            ["General news", "General chat", "Old general"]
        );
    }

    #[test]
    fn the_better_the_match_the_higher() {
        let rows = [
            room("Degenerate"),
            room("Old general"),
            room("General chat"),
            room("General"),
            room("Music"),
        ];
        assert_eq!(
            found(&rows, "GENER"),
            ["General chat", "General", "Old general", "Degenerate"]
        );
        assert_eq!(
            found(&rows, " general ").first().map(String::as_str),
            Some("General")
        );
    }

    #[test]
    fn words_match_in_any_order_and_all_must() {
        let rows = [room("Jana del Ray"), room("Jana Smith"), room("dev-hot")];
        assert_eq!(found(&rows, "ray jan"), ["Jana del Ray"]);
        assert_eq!(found(&rows, "hot"), ["dev-hot"]);
        assert_eq!(found(&rows, "dev-h"), ["dev-hot"]);
        assert!(found(&rows, "jana jones").is_empty());
    }

    #[test]
    fn a_word_with_a_symbol_starts_a_word_too() {
        let rows = [room("Old #general"), room("My #general")];
        let ranks: Vec<_> = rows
            .iter()
            .map(|row| rank(&row.name, None, "#gen"))
            .collect();
        assert_eq!(ranks, [Some(Rank::WordStarts); 2]);
    }

    #[test]
    fn a_spaces_name_finds_its_rooms_after_the_rooms_named_so() {
        let rows = [
            space("Work", &["General"]),
            room("General"),
            room("Workshop"),
            room("Music"),
        ];
        assert_eq!(found(&rows, "work"), ["Workshop", "General"]);
        assert_eq!(found(&rows, "work gen"), ["General"]);
        let general = found_rooms(&rows, "general", |_| ());
        assert_eq!(
            general
                .first()
                .and_then(|room| room.space)
                .map(AsRef::as_ref),
            Some("Work")
        );
    }
}
