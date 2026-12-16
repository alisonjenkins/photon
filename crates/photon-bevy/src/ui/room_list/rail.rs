//! The spaces rail: which slice of the room list is shown.
//!
//! Matrix spaces play the part of Discord servers. The rail holds, top to bottom:
//! - People: direct messages (rooms in the user's `m.direct`).
//! - Home: rooms that are neither a DM nor a space and sit in no joined space.
//! - Each top-level joined space: every room reachable through its children, subspaces
//!   flattened in. A subspace has no rail entry of its own.
//!
//! Spaces never show as rows: they are not chats.

use photon_api::strings::MessageId;
use photon_core::strings;
use std::collections::HashSet;

use bevy::prelude::*;
use photon_api::RoomId;
use photon_api::rooms::{RoomKind, RoomRow};

use super::badge_count;

/// One entry of the rail.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RailEntry {
    People,
    #[default]
    Home,
    /// A top-level space, by room id.
    Space(String),
}

/// The rail entry whose rooms the list shows.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct RailSelection {
    pub entry: RailEntry,
}

fn children(room: &RoomRow) -> &[RoomId] {
    match &room.kind {
        RoomKind::Space { children } => children,
        RoomKind::Room | RoomKind::Direct => &[],
    }
}

const fn is_space(room: &RoomRow) -> bool {
    matches!(room.kind, RoomKind::Space { .. })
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
    let spaces = || rooms.iter().filter(|room| is_space(room));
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
            .map(|space| space.id.as_str())
            .filter(|id| top.contains(id))
            .map(|id| RailEntry::Space(id.to_owned())),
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

/// The rows `entry` shows, in room-list order. Spaces are never rows.
#[must_use]
pub fn visible_rooms<'a>(rooms: &'a [RoomRow], entry: &RailEntry) -> Vec<&'a RoomRow> {
    let chats = rooms.iter().filter(|room| !is_space(room));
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
            let members = reachable(rooms, id);
            chats
                .filter(|room| members.contains(room.id.as_str()))
                .collect()
        }
    }
}

/// What a rail icon's badge shows for the rooms one entry holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RailUnread {
    /// The notifying messages summed, or the mentions summed when that is more.
    pub count: u32,
    /// The user is mentioned in at least one room.
    pub mentioned: bool,
    /// Something is new in at least one room, notifying or not.
    pub unread: bool,
}

/// The unread state over the rooms `entry` shows, for the rail's badge.
#[must_use]
pub fn rail_unread(rooms: &[RoomRow], entry: &RailEntry) -> RailUnread {
    let (mut counts, mut mentions, mut unread) = (0_u32, 0_u32, false);
    for room in visible_rooms(rooms, entry) {
        counts = counts.saturating_add(badge_count(room.unread));
        mentions = mentions.saturating_add(room.mentions);
        unread |= super::is_unread(room);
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
            .find(|room| room.id.as_str() == id)
            .map_or_else(|| id.clone(), |space| space.name.to_string()),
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
