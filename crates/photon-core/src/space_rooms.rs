//! The rooms of the space whose settings are open, served through `SpaceRoomsApi` (spec 021 R12).
//!
//! Each open bumps a generation, so an answer for a list that was closed or replaced is dropped.
//! A change that was saved shows at once; the space's own events only come with a later sync.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::space_rooms::{SpaceChange, SpaceRoom, SpaceRoomsVm};
use photon_api::{Observable, RoomId};
use photon_client::{SpaceChildEdit, SpaceChildren};

use crate::client_port::ClientPortError;
use crate::request_ui_wake;

/// The open list.
#[derive(Debug)]
pub struct SpaceRoomsShared {
    vm: Observable<Option<SpaceRoomsVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    vm: SpaceRoomsVm,
    /// Each room's place in the space, beside `vm.rooms`.
    places: Vec<Option<String>>,
}

/// The requests a change takes, and the list once they are all through.
#[derive(Debug)]
pub struct Change {
    pub generation: u64,
    pub space: RoomId,
    pub edits: Vec<SpaceChildEdit>,
    after: Vec<(SpaceRoom, Option<String>)>,
}

impl SpaceRoomsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<SpaceRoomsVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, state: MutexGuard<'_, State>) {
        let shown = state.open.as_ref().map(|open| open.vm.clone());
        drop(state);
        self.vm.publish(shown);
    }

    /// Open the list of `space`, empty, and return the generation it is read for.
    pub fn open(&self, space: RoomId) -> u64 {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.open = Some(Open {
            vm: SpaceRoomsVm {
                space,
                rooms: Arc::from([]),
                may_change: false,
                loading: true,
                failed: false,
                saving: false,
                save_failed: false,
            },
            places: Vec::new(),
        });
        self.publish(state);
        generation
    }

    /// The list opened as `generation` was read, or not.
    pub fn arrived(&self, generation: u64, answer: Result<SpaceChildren, ClientPortError>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.loading = false;
        match answer {
            Ok(read) => {
                open.vm.may_change = read.may_change;
                open.places = read.children.iter().map(|child| child.order.clone()).collect();
                open.vm.rooms = read.children.iter().map(room).collect();
            }
            Err(error) => {
                tracing::warn!(%error, "the space's rooms were not read");
                open.vm.failed = true;
            }
        }
        self.publish(state);
    }

    /// Start making `change`; `added` describes a room to add. `None` when nothing is to be
    /// sent.
    pub fn start(&self, change: &SpaceChange, added: Option<SpaceRoom>) -> Option<Change> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.vm.saving || !open.vm.may_change {
            return None;
        }
        let mut after: Vec<(SpaceRoom, Option<String>)> = open
            .vm
            .rooms
            .iter()
            .cloned()
            .zip(open.places.iter().cloned())
            .collect();
        let at = |room: &RoomId| after.iter().position(|(held, _)| held.room == *room);
        let edits = match change {
            SpaceChange::Add(room) => {
                let added = added.filter(|_| at(room).is_none())?;
                after.push((added, None));
                vec![SpaceChildEdit::Add(room.to_string())]
            }
            SpaceChange::Remove(room) => {
                let at = at(room)?;
                after.remove(at);
                vec![SpaceChildEdit::Remove(room.to_string())]
            }
            SpaceChange::Up(room) => {
                let from = at(room)?;
                let to = from.checked_sub(1)?;
                after.swap(from, to);
                place(&mut after, to)
            }
            SpaceChange::Down(room) => {
                let from = at(room)?;
                let to = from.saturating_add(1);
                if to >= after.len() {
                    return None;
                }
                after.swap(from, to);
                place(&mut after, to)
            }
        };
        open.vm.saving = true;
        open.vm.save_failed = false;
        let space = open.vm.space.clone();
        let shown = open.vm.clone();
        drop(state);
        self.vm.publish(Some(shown));
        Some(Change {
            generation,
            space,
            edits,
            after,
        })
    }

    /// `change` was saved.
    pub fn saved(&self, change: Change) {
        let mut state = self.state();
        if state.generation != change.generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let (rooms, places): (Vec<_>, Vec<_>) = change.after.into_iter().unzip();
        open.vm.rooms = rooms.into();
        open.places = places;
        open.vm.saving = false;
        self.publish(state);
    }

    /// A change to the list opened as `generation` was not saved, or only in part: `answer` is
    /// the space read again.
    pub fn not_saved(&self, generation: u64, answer: Result<SpaceChildren, ClientPortError>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.saving = false;
        open.vm.save_failed = true;
        if let Ok(read) = answer {
            open.places = read.children.iter().map(|child| child.order.clone()).collect();
            open.vm.rooms = read.children.iter().map(room).collect();
        }
        self.publish(state);
    }

    /// Close the list.
    pub fn close(&self) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        if state.open.take().is_some() {
            self.publish(state);
        }
    }
}

fn room(child: &photon_client::SpaceChild) -> SpaceRoom {
    let name = child.name.as_deref().map(str::trim);
    SpaceRoom {
        name: Arc::from(
            name.filter(|name| !name.is_empty())
                .unwrap_or(&child.room_id),
        ),
        room: RoomId::new(child.room_id.as_str()),
        avatar: child.avatar.as_deref().map(Arc::from),
    }
}

/// Give the room now at `at` a place between its neighbours, and return the requests for it.
///
/// Rooms with no place come after all that have one, so a room can only stand before others once
/// everything above it has a place too. The first move in a space nobody ordered therefore
/// writes one for each room from the top down to `at`. Later moves write one.
fn place(list: &mut [(SpaceRoom, Option<String>)], at: usize) -> Vec<SpaceChildEdit> {
    let place_of = |list: &[(SpaceRoom, Option<String>)], at: usize| {
        list.get(at).and_then(|(_, place)| place.clone())
    };
    let below = place_of(list, at.saturating_add(1));
    let above = at.checked_sub(1).map(|above| place_of(list, above));
    let one = match &above {
        None => between("", below.as_deref()),
        Some(Some(above)) => between(above, below.as_deref()),
        Some(None) => None,
    };
    if let (Some(new), Some((room, place))) = (one, list.get_mut(at)) {
        *place = Some(new.clone());
        return vec![SpaceChildEdit::Order(room.room.to_string(), new)];
    }
    // No place fits there: give every room down to this one a new place, and all that have one
    // below it, so they stay below.
    let last_placed = list.iter().rposition(|(_, place)| place.is_some());
    let count = last_placed.map_or(at, |last| last.max(at)).saturating_add(1);
    list.iter_mut()
        .take(count)
        .enumerate()
        .map(|(index, (room, place))| {
            let new = numbered(index);
            *place = Some(new.clone());
            SpaceChildEdit::Order(room.room.to_string(), new)
        })
        .collect()
}

/// The first and last characters a place may have (spec, `m.space.child`).
const FIRST: u8 = b' ';
const LAST: u8 = b'~';
/// How long a place may be.
const LONGEST: usize = 50;

/// The place for the room at `index` when all are given one: sorted, with room between.
fn numbered(index: usize) -> String {
    format!("{index:06}P")
}

/// A place that sorts after `above` and before `below`, or after everything when that is
/// `None`. `None` when none fits.
fn between(above: &str, below: Option<&str>) -> Option<String> {
    let mut new = Vec::new();
    // Whether `new` so far is all of what `below` starts with, so that it still bounds what may
    // follow.
    let mut bounded = below.is_some();
    for index in 0..LONGEST {
        let low = above.as_bytes().get(index).copied();
        let high = below
            .filter(|_| bounded)
            .map(|below| below.as_bytes().get(index).copied());
        // `above` has ended: anything from the first character up sorts after it.
        let low_value = low.map_or_else(|| u16::from(FIRST).saturating_sub(1), u16::from);
        let high_value = match high {
            None => u16::from(LAST).saturating_add(1),
            Some(Some(high)) => u16::from(high),
            // `below` has ended too, so nothing sorts before it here.
            Some(None) => return None,
        };
        let middle = low_value.midpoint(high_value);
        // A place must not end in the first character, or nothing would fit before it.
        if middle > low_value && middle < high_value && middle > u16::from(FIRST) {
            new.push(u8::try_from(middle).ok()?);
            return String::from_utf8(new).ok();
        }
        let next = low.unwrap_or(FIRST);
        if u16::from(next) > high_value {
            return None;
        }
        bounded = bounded && u16::from(next) == high_value;
        new.push(next);
    }
    None
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn a_place_between_two_sorts_between_them() {
        for (above, below) in [
            ("", None),
            ("", Some("a")),
            ("a", None),
            ("a", Some("b")),
            ("a", Some("aa")),
            ("a", Some("a!")),
            ("az", Some("b")),
            ("~~~", None),
            ("a", Some("a b")),
            ("000001P", Some("000002P")),
        ] {
            let new = between(above, below).expect("one fits");
            assert!(*new > *above, "{new:?} is not after {above:?}");
            assert!(below.is_none_or(|below| *new < *below), "{new:?}, {below:?}");
            assert!(new.bytes().all(|byte| (FIRST..=LAST).contains(&byte)));
        }
    }

    #[test]
    fn nothing_fits_where_places_touch_or_are_out_of_order() {
        for (above, below) in [("a", "a "), ("b", "a"), ("a", "a"), ("", " ")] {
            assert_eq!(between(above, Some(below)), None, "{above:?} {below:?}");
        }
    }

    #[test]
    fn many_moves_to_one_spot_end_in_none_not_in_a_place_too_long() {
        let mut below = "b".to_owned();
        let mut moves = 0;
        while let Some(new) = between("a", Some(&below)) {
            assert!(new.len() <= LONGEST && new < below);
            below = new;
            moves += 1;
        }
        assert!(moves > 50, "only {moves} moves fit");
    }

    fn list(places: &[Option<&str>]) -> Vec<(SpaceRoom, Option<String>)> {
        let room = |index: usize| SpaceRoom {
            room: RoomId::new(format!("!{index}:example.org")),
            name: Arc::from(""),
            avatar: None,
        };
        let places = places.iter().enumerate();
        places
            .map(|(index, place)| (room(index), place.map(ToOwned::to_owned)))
            .collect()
    }

    /// Whether the places keep the list in the order it is in.
    fn keeps_order(list: &[(SpaceRoom, Option<String>)]) -> bool {
        list.is_sorted_by_key(|(_, place)| (place.is_none(), place.clone()))
    }

    #[test]
    fn a_move_writes_one_place_once_the_rooms_above_have_theirs() {
        let mut rooms = list(&[Some("a"), None, Some("b"), None]);
        let edits = place(&mut rooms, 1);
        assert_eq!(edits.len(), 1);
        assert!(keeps_order(&rooms));
    }

    #[test]
    fn the_first_move_in_an_unordered_space_places_the_rooms_down_to_it() {
        let mut rooms = list(&[None, None, None, None]);
        assert_eq!(place(&mut rooms, 0).len(), 1, "to the top");
        let mut rooms = list(&[None, None, None, None]);
        assert_eq!(place(&mut rooms, 2).len(), 3);
        assert!(keeps_order(&rooms));
        assert_eq!(rooms[3].1, None);
    }

    #[test]
    fn rooms_whose_places_touch_all_get_new_ones() {
        let mut rooms = list(&[Some("a"), None, Some("a "), Some("c"), None]);
        assert_eq!(place(&mut rooms, 1).len(), 4);
        assert!(keeps_order(&rooms));
    }
}
