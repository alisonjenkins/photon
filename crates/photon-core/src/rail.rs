//! The spaces rail: which slice of the room list is shown.
//!
//! Matrix spaces play the part of Discord servers. The rail holds, top to bottom:
//! - People: direct messages (rooms in the user's `m.direct`).
//! - Home: rooms that are neither a DM nor a space and sit in no joined space.
//! - Each top-level joined space: every room reachable through its children, subspaces
//!   flattened in. A subspace has no rail entry of its own.
//!
//! Spaces never show as rows: they are not chats. A room or space that was replaced by one the
//! account is in shows nowhere.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::navigation::{RoomFilter, RoomSection, RoomSort};
pub use photon_api::navigation::{RailEntry, RailUnread};
use photon_api::room_menu::Place;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::{Membership, RoomKind, RoomRow};
use photon_api::strings::MessageId;

use crate::room_label::{badge_count, is_unread};
use crate::strings;

fn children(room: &RoomRow) -> &[RoomId] {
    match &room.kind {
        RoomKind::Space { children } if !room.replaced => children,
        _ => &[],
    }
}

#[must_use]
pub const fn is_space(room: &RoomRow) -> bool {
    matches!(room.kind, RoomKind::Space { .. })
}

const fn is_listed_chat(room: &RoomRow) -> bool {
    !is_space(room) && !room.replaced
}

/// The rail's entries: People, Home, then the top-level spaces.
///
/// Those the user put in order come first, in that order, and then the rest in room-list order.
/// A space that is a child of another joined space is not top level, unless a cycle leaves no
/// space above it.
#[must_use]
pub fn rail_entries(rooms: &[RoomRow]) -> Vec<RailEntry> {
    let nested: HashSet<&str> = rooms
        .iter()
        .filter(|room| is_space(room))
        .flat_map(|space| children(space).iter().map(RoomId::as_str))
        .collect();
    let spaces = || {
        rooms
            .iter()
            .filter(|room| is_space(room) && !room.replaced)
    };
    let mut top: Vec<&str> = spaces()
        .map(|space| space.id.as_str())
        .filter(|id| !nested.contains(id))
        .collect();
    // Spaces that only name each other have no top: the first of each such group, in
    // room-list order, stands for the rest so none drops off the rail.
    let mut covered: HashSet<&str> = top.iter().flat_map(|id| reachable(rooms, id)).collect();
    for space in spaces() {
        let id = space.id.as_str();
        if !covered.contains(id) {
            covered.extend(reachable(rooms, id));
            top.push(id);
        }
    }
    let mut shown: Vec<&RoomRow> = spaces()
        .filter(|space| top.contains(&space.id.as_str()))
        .collect();
    shown.sort_by_key(|space| (space.space_order.is_none(), space.space_order.as_deref()));
    let mut entries = vec![RailEntry::People, RailEntry::Home];
    entries.extend(
        shown
            .into_iter()
            .map(|space| RailEntry::Space(space.id.clone())),
    );
    entries
}

/// Every room id reachable from `space_id` through `m.space.child`, the space itself and
/// subspaces included. A cycle stops at a space already seen.
fn reachable<'a>(rooms: &'a [RoomRow], space_id: &'a str) -> HashSet<&'a str> {
    let mut seen = HashSet::from([space_id]);
    let mut queue = vec![space_id];
    while let Some(id) = queue.pop() {
        let Some(space) = rooms.iter().find(|room| room.id.as_str() == id) else {
            continue;
        };
        for child in children(space) {
            if seen.insert(child.as_str()) {
                queue.push(child.as_str());
            }
        }
    }
    seen
}

/// The rows `entry` shows, in room-list order. Spaces and archived rooms are never rows.
#[must_use]
pub fn visible_rooms<'a>(rooms: &'a [RoomRow], entry: &RailEntry) -> Vec<&'a RoomRow> {
    let mut rows = rooms_of(rooms, entry);
    rows.retain(|room| !room.archived);
    rows
}

/// The rooms under `entry`, archived ones too, in room-list order.
fn rooms_of<'a>(rooms: &'a [RoomRow], entry: &RailEntry) -> Vec<&'a RoomRow> {
    let chats = rooms.iter().filter(|room| is_listed_chat(room));
    match entry {
        RailEntry::People => chats.filter(|room| room.kind == RoomKind::Direct).collect(),
        RailEntry::Home => {
            let in_a_space: HashSet<&str> = rooms
                .iter()
                .flat_map(|room| children(room).iter().map(RoomId::as_str))
                .collect();
            chats
                .filter(|room| {
                    room.kind == RoomKind::Room && !in_a_space.contains(room.id.as_str())
                })
                .collect()
        }
        RailEntry::Space(id) => {
            let members = reachable(rooms, id.as_str());
            chats
                .filter(|room| members.contains(room.id.as_str()))
                .collect()
        }
    }
}

/// The rows `entry` shows through `filter`, in room-list order; `kept` is one the filter lets
/// through whatever it is.
///
/// On Home a filter looks through every chat, so that a favourite or an
/// unread room is found without knowing which space holds it.
#[must_use]
pub fn filtered_rooms<'a>(
    rooms: &'a [RoomRow],
    entry: &RailEntry,
    filter: RoomFilter,
    kept: Option<&RoomId>,
) -> Vec<&'a RoomRow> {
    let mut rows = match (entry, filter) {
        (RailEntry::Home, filter) if filter != RoomFilter::All => {
            return every_chat(rooms, filter, kept);
        }
        _ => rooms_of(rooms, entry),
    };
    rows.retain(|room| kept == Some(&room.id) || lets_through(filter, room));
    rows
}

/// Every chat `filter` lets through, whichever spaces it is in, and the `kept` one.
#[must_use]
pub fn every_chat<'a>(
    rooms: &'a [RoomRow],
    filter: RoomFilter,
    kept: Option<&RoomId>,
) -> Vec<&'a RoomRow> {
    rooms
        .iter()
        .filter(|room| is_listed_chat(room))
        .filter(|room| kept == Some(&room.id) || lets_through(filter, room))
        .collect()
}

/// Add to `listed` the favourites of `rooms` that it leaves out.
pub fn add_favourites<'a>(listed: &mut Vec<&'a RoomRow>, rooms: &'a [RoomRow]) {
    let have: HashSet<&RoomId> = listed.iter().map(|room| &room.id).collect();
    let more: Vec<&RoomRow> = rooms
        .iter()
        .filter(|room| {
            room.tag == RoomTag::Favourite
                && room.membership == Membership::Joined
                && is_listed_chat(room)
                && !room.archived
                && !have.contains(&room.id)
        })
        .collect();
    listed.extend(more);
    // Back in room-list order, which the sections keep.
    listed.sort_by_key(|room| room.order_key);
}

/// Where the user's own heading `name` comes among theirs: by its letters, and two that
/// differ only in case beside each other.
#[must_use]
pub fn heading_order(name: &Arc<str>) -> (String, Arc<str>) {
    (name.to_lowercase(), Arc::clone(name))
}

/// Which space inside the one shown each of its rooms belongs to: its place among them, and
/// its id. A room that is also in the shown space itself is in none, and one in several is in
/// the first.
#[derive(Debug, Default)]
pub struct Inside<'a>(HashMap<&'a str, (usize, &'a RoomId)>);

impl<'a> Inside<'a> {
    /// The spaces inside the one `entry` shows, in the order it gives them. An entry that is no
    /// space has none.
    #[must_use]
    pub fn of(rooms: &'a [RoomRow], entry: &RailEntry) -> Self {
        let RailEntry::Space(shown) = entry else {
            return Self::default();
        };
        let Some(shown) = rooms.iter().find(|room| room.id == *shown) else {
            return Self::default();
        };
        let own: HashSet<&str> = children(shown).iter().map(RoomId::as_str).collect();
        let mut places = HashMap::new();
        let spaces = children(shown)
            .iter()
            .filter(|child| rooms.iter().any(|room| is_space(room) && room.id == **child));
        for (place, space) in spaces.enumerate() {
            for room in reachable(rooms, space.as_str()) {
                if !own.contains(room) {
                    places.entry(room).or_insert((place, space));
                }
            }
        }
        Self(places)
    }

    /// The section of the list `room` is in.
    #[must_use]
    pub fn section(&self, room: &RoomRow) -> RoomSection {
        if room.membership == Membership::Invited {
            return RoomSection::Invites;
        }
        match (room.tag, &room.own_section) {
            (RoomTag::Favourite, _) => RoomSection::Favourites,
            (_, Some(own)) => RoomSection::Own(Arc::clone(own)),
            (RoomTag::None, None) => self
                .0
                .get(room.id.as_str())
                .map_or(RoomSection::Rooms, |(_, space)| {
                    RoomSection::Space((*space).clone())
                }),
            (RoomTag::LowPriority, None) => RoomSection::LowPriority,
        }
    }

    /// Where `room`'s section comes in the list.
    fn rank(&self, room: &RoomRow) -> (u8, usize, Option<(String, Arc<str>)>) {
        match self.section(room) {
            RoomSection::Invites => (0, 0, None),
            RoomSection::Favourites => (1, 0, None),
            RoomSection::Own(name) => (2, 0, Some(heading_order(&name))),
            RoomSection::Rooms => (3, 0, None),
            RoomSection::Space(_) => {
                let place = self.0.get(room.id.as_str()).map_or(0, |(place, _)| *place);
                (4, place, None)
            }
            RoomSection::LowPriority => (5, 0, None),
        }
    }
}

/// Put `rows`, which are in room-list order, in their sections, each in the order of `sort`.
/// The rooms the user put in order by hand come first in theirs.
pub fn in_order(rows: &mut [&RoomRow], inside: &Inside<'_>, sort: RoomSort) {
    match sort {
        // Stable, so each section keeps the list's order.
        RoomSort::Newest => rows.sort_by_cached_key(|row| (inside.rank(row), by_hand(row))),
        RoomSort::Name => {
            rows.sort_by_cached_key(|row| {
                (inside.rank(row), by_hand(row), row.name.to_lowercase())
            });
        }
    }
}

/// Where `row` comes in its section by hand: after every room that has a place when it has none.
const fn by_hand(row: &RoomRow) -> (bool, Option<Place>) {
    (row.place.is_none(), row.place)
}

fn lets_through(filter: RoomFilter, room: &RoomRow) -> bool {
    if room.archived {
        return filter == RoomFilter::Archived;
    }
    let invited = room.membership == Membership::Invited;
    match filter {
        RoomFilter::All => true,
        RoomFilter::Unread => invited || is_unread(room),
        RoomFilter::People => room.kind == RoomKind::Direct,
        RoomFilter::Favourites => room.tag == RoomTag::Favourite,
        RoomFilter::Mentions => invited || room.mentions > 0,
        RoomFilter::Archived => false,
    }
}

/// The unread state over the rooms `entry` shows, for the rail's badge.
#[must_use]
pub fn rail_unread(rooms: &[RoomRow], entry: &RailEntry) -> RailUnread {
    unread_over(visible_rooms(rooms, entry))
}

/// The unread state over every room, for the tray icon.
#[must_use]
pub fn unread_everywhere(rooms: &[RoomRow]) -> RailUnread {
    unread_over(rooms.iter().filter(|room| !is_space(room)))
}

/// The unread state over `rooms` together.
pub fn unread_over<'a>(rooms: impl IntoIterator<Item = &'a RoomRow>) -> RailUnread {
    let (mut counts, mut mentions, mut unread) = (0_u32, 0_u32, false);
    for room in rooms {
        counts = counts.saturating_add(badge_count(room.unread));
        mentions = mentions.saturating_add(room.mentions);
        unread |= is_unread(room);
    }
    RailUnread {
        count: counts.max(mentions),
        mentioned: mentions > 0,
        unread,
    }
}

/// The list's heading for `entry`: "People", "Home", or the space's name.
#[must_use]
pub fn rail_title(rooms: &[RoomRow], entry: &RailEntry) -> String {
    match entry {
        RailEntry::People => strings::text(MessageId::RailPeople).to_owned(),
        RailEntry::Home => strings::text(MessageId::RailHome).to_owned(),
        RailEntry::Space(id) => rooms
            .iter()
            .find(|room| &room.id == id)
            .map_or_else(|| id.to_string(), |space| space.name.to_string()),
    }
}

/// The entry one step from `current`: up when `down` is false. Stops at either end; an
/// entry no longer on the rail moves to Home.
#[must_use]
pub fn rail_moved(entries: &[RailEntry], current: &RailEntry, down: bool) -> RailEntry {
    let Some(index) = entries.iter().position(|entry| entry == current) else {
        return RailEntry::Home;
    };
    let next = if down {
        index.saturating_add(1).min(entries.len().saturating_sub(1))
    } else {
        index.saturating_sub(1)
    };
    entries.get(next).cloned().unwrap_or_default()
}
