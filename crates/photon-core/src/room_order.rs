//! Putting rooms in order by hand, under the favourites and the user's own headings.
//!
//! Matrix keeps a room's place as a number from 0 to 1 on its tag. A move writes only the moved
//! room's when there is a number between those of its new neighbours. Otherwise the rooms down
//! to the last one placed by hand get new ones, evenly apart.

use photon_api::RoomId;
use photon_api::navigation::{RoomSection, RoomSort};
use photon_api::room_menu::{DropAt, Place, RoomMove};
use photon_api::rooms::{Membership, RoomRow};

use crate::rail::{Inside, in_order};

/// One move of a room: the rooms under its heading in their new order, and which it is.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    rooms: Vec<(RoomId, Option<Place>)>,
    moved: usize,
}

impl Step {
    /// `room` moved past the next room of its heading that is among `visible`, in the order of
    /// `sort`. Rooms under the heading that are not listed now, such as those of another space,
    /// keep their order around it. `None` when there is none to move past, or the room's
    /// heading is not one that is put in order by hand.
    pub fn of(
        rows: &[RoomRow],
        visible: &[RoomId],
        sort: RoomSort,
        room: &RoomId,
        step: RoomMove,
    ) -> Option<Self> {
        let under = under_heading(rows, sort, room)?;
        let from = under.iter().position(|row| row.id == *room)?;
        let listed = |row: &&RoomRow| visible.contains(&row.id);
        let to = match step {
            RoomMove::Up => under.get(..from)?.iter().rposition(listed)?,
            RoomMove::Down => {
                let after = from.checked_add(1)?;
                let past = under.get(after..)?.iter().position(listed)?;
                after.checked_add(past)?
            }
        };
        Some(Self::to(under, from, to))
    }

    /// `room` put next to `onto`, in the order of `sort`. `None` when they are not under one
    /// heading that is put in order by hand, or it is there already.
    pub fn beside(
        rows: &[RoomRow],
        sort: RoomSort,
        room: &RoomId,
        onto: &RoomId,
        at: DropAt,
    ) -> Option<Self> {
        let under = under_heading(rows, sort, room)?;
        let from = under.iter().position(|row| row.id == *room)?;
        let onto = under.iter().position(|row| row.id == *onto)?;
        let next = match at {
            DropAt::Above => onto,
            DropAt::Into | DropAt::Below => onto.checked_add(1)?,
        };
        // The rooms below it come up by one as it is taken out.
        let to = if from < next { next.checked_sub(1)? } else { next };
        (from != to).then(|| Self::to(under, from, to))
    }

    fn to(mut under: Vec<&RoomRow>, from: usize, to: usize) -> Self {
        let row = under.remove(from);
        under.insert(to, row);
        Self {
            rooms: under
                .into_iter()
                .map(|row| (row.id.clone(), row.place))
                .collect(),
            moved: to,
        }
    }

    /// The places to give so that the rooms come in this order.
    pub fn places(self) -> Vec<(RoomId, Place)> {
        if let Some(place) = self.between() {
            return self
                .rooms
                .into_iter()
                .nth(self.moved)
                .map(|(room, _)| (room, place))
                .into_iter()
                .collect();
        }
        // Rooms with no place come after all that have one, so those down to the last that has
        // one, and to the moved room, need theirs.
        let last = self.rooms.iter().rposition(|(_, place)| place.is_some());
        let placed = last.unwrap_or(0).max(self.moved).saturating_add(1);
        let apart = f64::from(u32::try_from(placed).unwrap_or(u32::MAX)) + 1.0;
        (1_u32..)
            .zip(self.rooms.into_iter().take(placed))
            .map(|(nth, (room, before))| (room, before, Place::new(f64::from(nth) / apart)))
            .filter(|(_, before, place)| *before != Some(*place))
            .map(|(room, _, place)| (room, place))
            .collect()
    }

    /// A place for the moved room alone, between those of the rooms around it. `None` when one
    /// above it has no place, or there is no number between.
    fn between(&self) -> Option<Place> {
        let above = match self.moved.checked_sub(1) {
            Some(above) => self.rooms.get(above)?.1?.order(),
            None => 0.0,
        };
        // The end when the room below has no place: it comes after any that has.
        let below = self
            .rooms
            .get(self.moved.checked_add(1)?)
            .and_then(|(_, place)| *place)
            .map_or(1.0, Place::order);
        let middle = f64::midpoint(above, below);
        (above < middle && middle < below).then(|| Place::new(middle))
    }
}

/// The rooms under the heading of `room`, in the order of `sort`. `None` when its heading is not
/// one that is put in order by hand.
fn under_heading<'a>(
    rows: &'a [RoomRow],
    sort: RoomSort,
    room: &RoomId,
) -> Option<Vec<&'a RoomRow>> {
    // Neither heading depends on the space that is shown.
    let inside = Inside::default();
    let heading = rows
        .iter()
        .find(|row| row.id == *room && row.membership == Membership::Joined)
        .map(|row| inside.section(row))
        .filter(|section| matches!(section, RoomSection::Favourites | RoomSection::Own(_)))?;
    let mut under: Vec<&RoomRow> = rows
        .iter()
        .filter(|row| row.membership == Membership::Joined && inside.section(row) == heading)
        .collect();
    in_order(&mut under, &inside, sort);
    Some(under)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use photon_api::room_menu::RoomTag;

    use super::*;

    /// A favourite for each name, those with a number placed there.
    fn favourites(rooms: &[(&str, Option<f64>)]) -> Vec<RoomRow> {
        rooms
            .iter()
            .map(|(name, order)| RoomRow {
                tag: RoomTag::Favourite,
                place: order.map(Place::new),
                ..RoomRow::new(RoomId::new(*name), *name)
            })
            .collect()
    }

    fn ids(rows: &[RoomRow]) -> Vec<RoomId> {
        rows.iter().map(|row| row.id.clone()).collect()
    }

    /// Move `room`, and give the names in their order after, and how many places were written.
    fn moved(rows: &mut [RoomRow], room: &str, step: RoomMove) -> (Vec<String>, usize) {
        let visible = ids(rows);
        moved_among(rows, &visible, room, step)
    }

    fn moved_among(
        rows: &mut [RoomRow],
        visible: &[RoomId],
        room: &str,
        step: RoomMove,
    ) -> (Vec<String>, usize) {
        let step = Step::of(rows, visible, RoomSort::Newest, &RoomId::new(room), step);
        let places = step.map(Step::places).unwrap_or_default();
        for (room, place) in &places {
            for row in rows.iter_mut().filter(|row| row.id == *room) {
                row.place = Some(*place);
            }
        }
        let mut listed: Vec<&RoomRow> = rows.iter().collect();
        in_order(&mut listed, &Inside::default(), RoomSort::Newest);
        let names = listed.iter().map(|row| row.name.to_string()).collect();
        (names, places.len())
    }

    #[test]
    fn the_first_move_places_only_the_rooms_above() {
        let mut rows = favourites(&[("a", None), ("b", None), ("c", None), ("d", None)]);
        let after = moved(&mut rows, "c", RoomMove::Up);
        assert_eq!(after, (vec!["a".into(), "c".into(), "b".into(), "d".into()], 2));
        let after = moved(&mut rows, "a", RoomMove::Down);
        assert_eq!(after, (vec!["c".into(), "a".into(), "b".into(), "d".into()], 1));
    }

    #[test]
    fn a_room_goes_between_two_that_have_places_with_one_write() {
        let mut rows = favourites(&[("a", Some(0.2)), ("b", Some(0.4)), ("c", Some(0.6))]);
        let after = moved(&mut rows, "c", RoomMove::Up);
        assert_eq!(after, (vec!["a".into(), "c".into(), "b".into()], 1));
        let after = moved(&mut rows, "c", RoomMove::Up);
        assert_eq!(after, (vec!["c".into(), "a".into(), "b".into()], 1));
    }

    #[test]
    fn rooms_with_the_same_place_are_spread_out() {
        let mut rows = favourites(&[("a", Some(0.5)), ("b", Some(0.5)), ("c", Some(0.5))]);
        let (names, _) = moved(&mut rows, "c", RoomMove::Up);
        assert_eq!(names, ["a", "c", "b"]);
    }

    #[test]
    fn a_placed_room_goes_down_past_one_that_has_no_place() {
        let mut rows = favourites(&[("a", Some(0.5)), ("b", None), ("c", None)]);
        let (names, _) = moved(&mut rows, "a", RoomMove::Down);
        assert_eq!(names, ["b", "a", "c"]);
    }

    #[test]
    fn a_hundred_moves_to_and_fro_still_work() {
        let mut rows = favourites(&[("a", None), ("b", None), ("c", None)]);
        for _ in 0..100 {
            let (names, _) = moved(&mut rows, "c", RoomMove::Up);
            assert_eq!(names, ["a", "c", "b"]);
            let (names, _) = moved(&mut rows, "c", RoomMove::Down);
            assert_eq!(names, ["a", "b", "c"]);
        }
    }

    #[test]
    fn a_room_moves_past_the_next_listed_one() {
        let mut rows = favourites(&[("a", None), ("hidden", None), ("c", None)]);
        let visible = [RoomId::new("a"), RoomId::new("c")];
        let (names, _) = moved_among(&mut rows, &visible, "c", RoomMove::Up);
        assert_eq!(names, ["c", "a", "hidden"]);
    }

    #[test]
    fn only_favourites_and_own_headings_are_put_in_order_and_not_past_an_end() {
        let mut rows = favourites(&[("a", None), ("b", None)]);
        rows.push(RoomRow::new(RoomId::new("plain"), "plain"));
        rows.push(RoomRow {
            own_section: Some(Arc::from("Work")),
            ..RoomRow::new(RoomId::new("work"), "work")
        });
        let visible = ids(&rows);
        let step = |room, step| {
            Step::of(&rows, &visible, RoomSort::Newest, &RoomId::new(room), step).is_some()
        };
        assert!(step("a", RoomMove::Down) && !step("a", RoomMove::Up));
        assert!(step("b", RoomMove::Up) && !step("b", RoomMove::Down));
        for room in ["plain", "work", "nowhere"] {
            assert!(!step(room, RoomMove::Up) && !step(room, RoomMove::Down));
        }
    }

    #[test]
    fn a_dragged_room_goes_next_to_the_one_it_is_dropped_on() {
        let names = ["a", "b", "c", "d"];
        let after = |room: &str, onto: &str, at| {
            let mut rows = favourites(&names.map(|name| (name, None)));
            let (room, onto) = (RoomId::new(room), RoomId::new(onto));
            let step = Step::beside(&rows, RoomSort::Newest, &room, &onto, at)?;
            for (room, place) in step.places() {
                for row in rows.iter_mut().filter(|row| row.id == room) {
                    row.place = Some(place);
                }
            }
            let mut listed: Vec<&RoomRow> = rows.iter().collect();
            in_order(&mut listed, &Inside::default(), RoomSort::Newest);
            Some(listed.iter().map(|row| &*row.name).collect::<String>())
        };
        assert_eq!(after("d", "a", DropAt::Above).as_deref(), Some("dabc"));
        assert_eq!(after("d", "a", DropAt::Below).as_deref(), Some("adbc"));
        assert_eq!(after("a", "c", DropAt::Above).as_deref(), Some("bacd"));
        assert_eq!(after("a", "d", DropAt::Below).as_deref(), Some("bcda"));
        for (room, onto, at) in [
            ("b", "a", DropAt::Below),
            ("b", "c", DropAt::Above),
            ("b", "b", DropAt::Below),
            ("b", "gone", DropAt::Below),
        ] {
            assert_eq!(after(room, onto, at), None, "{room} {onto}");
        }
    }
}
