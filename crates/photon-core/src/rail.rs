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

use std::collections::HashSet;

use photon_api::RoomId;
use photon_api::navigation::{RoomFilter, RoomSection, RoomSort};
pub use photon_api::navigation::{RailEntry, RailUnread};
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

/// The rail's entries: People, Home, then the top-level spaces in room-list order. A space
/// that is a child of another joined space is not top level, unless a cycle leaves no space
/// above it.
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
    let mut entries = vec![RailEntry::People, RailEntry::Home];
    entries.extend(
        spaces()
            .filter(|space| top.contains(&space.id.as_str()))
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

/// The section of the list `room` is in.
#[must_use]
pub fn section_of(room: &RoomRow) -> RoomSection {
    match room.tag {
        _ if room.membership == Membership::Invited => RoomSection::Invites,
        RoomTag::Favourite => RoomSection::Favourites,
        RoomTag::None => RoomSection::Rooms,
        RoomTag::LowPriority => RoomSection::LowPriority,
    }
}

/// Put `rows`, which are in room-list order, in their sections, each in the order of `sort`.
pub fn in_order(rows: &mut [&RoomRow], sort: RoomSort) {
    match sort {
        // Stable, so each section keeps the list's order.
        RoomSort::Newest => rows.sort_by_key(|row| section_of(row)),
        RoomSort::Name => {
            rows.sort_by_cached_key(|row| (section_of(row), row.name.to_lowercase()));
        }
    }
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
