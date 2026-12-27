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

/// The rooms of the list and which of them each space holds, found once for everything that
/// asks.
#[derive(Debug)]
pub struct RoomTree<'a> {
    rows: &'a [RoomRow],
    /// Where each room is in `rows`.
    at: HashMap<&'a str, usize>,
    /// For each of `rows`, where the rooms it names as its children are. A child the account is
    /// not in is left out: nothing shows it.
    children: Vec<Vec<usize>>,
}

impl<'a> RoomTree<'a> {
    #[must_use]
    pub fn of(rows: &'a [RoomRow]) -> Self {
        let at: HashMap<&str, usize> = rows
            .iter()
            .enumerate()
            .map(|(index, room)| (room.id.as_str(), index))
            .collect();
        let children = rows
            .iter()
            .map(|room| {
                let named = children(room).iter();
                named.filter_map(|id| at.get(id.as_str()).copied()).collect()
            })
            .collect();
        Self { rows, at, children }
    }

    fn room(&self, id: &RoomId) -> Option<&'a RoomRow> {
        self.rows.get(*self.at.get(id.as_str())?)
    }

    /// Whether each of the rows is the child of a space.
    fn nested(&self) -> Vec<bool> {
        let mut nested = vec![false; self.rows.len()];
        for &child in self.children.iter().flatten() {
            if let Some(nested) = nested.get_mut(child) {
                *nested = true;
            }
        }
        nested
    }

    /// Every room reachable from `space` through `m.space.child` and not in `seen` yet, the
    /// space itself and subspaces included. A cycle stops at a space already seen.
    fn reach(&self, space: usize, seen: &mut [bool]) -> Vec<usize> {
        let mut found = Vec::new();
        let mut queue = vec![space];
        while let Some(room) = queue.pop() {
            let Some(seen) = seen.get_mut(room).filter(|seen| !**seen) else {
                continue;
            };
            *seen = true;
            found.push(room);
            queue.extend(self.children.get(room).into_iter().flatten());
        }
        found
    }

    /// Where every room is that `space` holds, itself included, in no order.
    fn held_by(&self, space: &RoomId) -> Vec<usize> {
        self.at.get(space.as_str()).map_or_else(Vec::new, |&space| {
            self.reach(space, &mut vec![false; self.rows.len()])
        })
    }

    /// The rail's entries: People, Home, then the top-level spaces.
    ///
    /// Those the user put in order come first, in that order, and then the rest in room-list
    /// order. A space that is a child of another joined space is not top level, unless a cycle
    /// leaves no space above it.
    #[must_use]
    pub fn entries(&self) -> Vec<RailEntry> {
        let nested = self.nested();
        let spaces: Vec<(usize, &RoomRow)> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, room)| is_space(room) && !room.replaced)
            .collect();
        let mut covered = vec![false; self.rows.len()];
        let mut top: HashSet<usize> = HashSet::new();
        for &(at, _) in &spaces {
            if nested.get(at) == Some(&false) {
                self.reach(at, &mut covered);
                top.insert(at);
            }
        }
        // Spaces that only name each other have no top: the first of each such group, in
        // room-list order, stands for the rest so none drops off the rail.
        for &(at, _) in &spaces {
            if covered.get(at) == Some(&false) {
                self.reach(at, &mut covered);
                top.insert(at);
            }
        }
        let mut shown: Vec<&RoomRow> = spaces
            .into_iter()
            .filter_map(|(at, space)| top.contains(&at).then_some(space))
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

    /// The rows `entry` shows, in room-list order. Spaces and archived rooms are never rows.
    #[must_use]
    pub fn visible(&self, entry: &RailEntry) -> Vec<&'a RoomRow> {
        let mut rows = self.under(entry);
        rows.retain(|room| !room.archived);
        rows
    }

    /// The rooms under `entry`, archived ones too, in room-list order.
    fn under(&self, entry: &RailEntry) -> Vec<&'a RoomRow> {
        match entry {
            RailEntry::People => self
                .rows
                .iter()
                .filter(|room| room.kind == RoomKind::Direct && is_listed_chat(room))
                .collect(),
            RailEntry::Home => self
                .rows
                .iter()
                .zip(self.nested())
                .filter(|(room, nested)| {
                    !nested && room.kind == RoomKind::Room && is_listed_chat(room)
                })
                .map(|(room, _)| room)
                .collect(),
            RailEntry::Space(space) => {
                let mut held = self.held_by(space);
                held.sort_unstable();
                self.chats_at(&held).collect()
            }
        }
    }

    /// The chats among the rows at these places.
    fn chats_at(&self, places: &[usize]) -> impl Iterator<Item = &'a RoomRow> {
        places
            .iter()
            .filter_map(|&at| self.rows.get(at))
            .filter(|room| is_listed_chat(room))
    }

    /// The rows `entry` shows through `filter`, in room-list order; `kept` is one the filter
    /// lets through whatever it is.
    ///
    /// On Home a filter looks through every chat, so that a favourite or an unread room is
    /// found without knowing which space holds it.
    #[must_use]
    pub fn filtered(
        &self,
        entry: &RailEntry,
        filter: RoomFilter,
        kept: Option<&RoomId>,
    ) -> Vec<&'a RoomRow> {
        if *entry == RailEntry::Home && filter != RoomFilter::All {
            return every_chat(self.rows, filter, kept);
        }
        let mut rows = self.under(entry);
        rows.retain(|room| kept == Some(&room.id) || lets_through(filter, room));
        rows
    }

    /// The unread state over the rooms `entry` shows, for the rail's badge.
    #[must_use]
    pub fn unread(&self, entry: &RailEntry) -> RailUnread {
        match entry {
            RailEntry::Space(space) => {
                let held = self.held_by(space);
                unread_over(self.chats_at(&held).filter(|room| !room.archived))
            }
            RailEntry::People | RailEntry::Home => unread_over(self.visible(entry)),
        }
    }

    /// The list's heading for `entry`: "People", "Home", or the space's name.
    #[must_use]
    pub fn title(&self, entry: &RailEntry) -> Arc<str> {
        match entry {
            RailEntry::People => strings::text(MessageId::RailPeople).into(),
            RailEntry::Home => strings::text(MessageId::RailHome).into(),
            RailEntry::Space(id) => self
                .room(id)
                .map_or_else(|| id.as_str().into(), |space| Arc::clone(&space.name)),
        }
    }

    /// The picture of the space `entry` is, if it has one.
    #[must_use]
    pub fn avatar(&self, entry: &RailEntry) -> Option<Arc<str>> {
        match entry {
            RailEntry::Space(id) => self.room(id)?.avatar.clone(),
            RailEntry::People | RailEntry::Home => None,
        }
    }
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

/// Add to `listed`, which is in room-list order, the favourites of `rooms` that it leaves out,
/// each at its place.
pub fn add_favourites<'a>(listed: &mut Vec<&'a RoomRow>, rooms: &'a [RoomRow]) {
    let is_favourite = |room: &RoomRow| {
        room.tag == RoomTag::Favourite
            && room.membership == Membership::Joined
            && is_listed_chat(room)
            && !room.archived
    };
    let have: HashSet<&RoomId> = listed.iter().map(|room| &room.id).collect();
    *listed = rooms
        .iter()
        .filter(|room| is_favourite(room) || have.contains(&room.id))
        .collect();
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
    pub fn of(tree: &RoomTree<'a>, entry: &RailEntry) -> Self {
        let RailEntry::Space(shown) = entry else {
            return Self::default();
        };
        let own = tree
            .at
            .get(shown.as_str())
            .and_then(|&shown| tree.children.get(shown))
            .map_or(&[][..], Vec::as_slice);
        let mut directly = vec![false; tree.rows.len()];
        for &child in own {
            if let Some(directly) = directly.get_mut(child) {
                *directly = true;
            }
        }
        let mut places = HashMap::new();
        let spaces = own
            .iter()
            .filter_map(|&child| Some((child, tree.rows.get(child)?)))
            .filter(|(_, room)| is_space(room));
        for (place, (at, space)) in spaces.enumerate() {
            for held in tree.reach(at, &mut vec![false; tree.rows.len()]) {
                if directly.get(held) == Some(&false)
                    && let Some(room) = tree.rows.get(held)
                {
                    places.entry(room.id.as_str()).or_insert((place, &space.id));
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
