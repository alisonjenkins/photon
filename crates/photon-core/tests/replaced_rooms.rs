//! A room that was upgraded gives its place in the lists to the new one (spec 021 R11), over the
//! fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::navigation::{NavigationApi, RailEntry, RoomFilter};
use photon_api::rooms::RoomsApi;
use photon_client::{Membership, RoomKind, RoomSummary, RoomVersions, UnreadCounts};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const OLD: &str = "!old:example.org";
const NEW: &str = "!new:example.org";
const OLD_SPACE: &str = "!old-space:example.org";
const NEW_SPACE: &str = "!new-space:example.org";

fn old() -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: 2,
            notifications: 2,
            highlights: 0,
        },
        versions: RoomVersions {
            before: None,
            after: Some(NEW.to_owned()),
        },
        ..room_summary(OLD)
    }
}

fn new() -> RoomSummary {
    RoomSummary {
        versions: RoomVersions {
            before: Some(OLD.to_owned()),
            after: None,
        },
        ..room_summary(NEW)
    }
}

fn core(rooms: impl IntoIterator<Item = RoomSummary>) -> FakeCore {
    let client = rooms
        .into_iter()
        .fold(fake_client(), |client, room| client.with_room(room, Vec::new()));
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core
}

fn listed(core: &FakeCore) -> Vec<String> {
    let nav = core.navigation().snapshot();
    nav.visible.iter().map(ToString::to_string).collect()
}

#[test]
fn a_replaced_room_is_in_no_list_and_counts_nowhere() {
    let core = core([old(), new()]);
    assert_eq!(listed(&core), [NEW]);
    let nav = core.navigation().snapshot();
    assert!(nav.rail.iter().all(|item| !item.unread.unread), "{nav:?}");
    let found = core.switcher("").rows;
    let found: Vec<&str> = found.iter().map(|row| row.room.as_str()).collect();
    assert_eq!(found, [NEW]);
    core.filter_rooms(RoomFilter::Unread);
    assert!(listed(&core).is_empty());
}

#[test]
fn a_replaced_room_is_not_listed_without_the_rail_either() {
    let core = core([old(), new()]);
    core.hide_rail(true);
    assert_eq!(listed(&core), [NEW]);
}

#[test]
fn the_old_room_stays_until_the_account_is_in_the_new_one() {
    assert_eq!(listed(&core([old()])), [OLD]);
    let invited = RoomSummary {
        membership: Membership::Invited,
        ..new()
    };
    // Invites stand first.
    assert_eq!(listed(&core([old(), invited])), [NEW, OLD]);
}

#[test]
fn a_room_cannot_hide_behind_one_that_does_not_say_it_replaced_it() {
    let unrelated = room_summary(NEW);
    assert_eq!(listed(&core([old(), unrelated])), [OLD, NEW]);
}

#[test]
fn a_replaced_space_leaves_the_rail_and_lets_go_of_its_rooms() {
    let space = |id: &str, children: &[&str], before: Option<&str>, after: Option<&str>| {
        RoomSummary {
            kind: RoomKind::Space {
                children: children.iter().map(ToString::to_string).collect(),
            },
            versions: RoomVersions {
                before: before.map(ToOwned::to_owned),
                after: after.map(ToOwned::to_owned),
            },
            ..room_summary(id)
        }
    };
    let core = core([
        space(OLD_SPACE, &[NEW], None, Some(NEW_SPACE)),
        space(NEW_SPACE, &[], Some(OLD_SPACE), None),
        room_summary(NEW),
    ]);
    let nav = core.navigation().snapshot();
    let entries: Vec<&RailEntry> = nav.rail.iter().map(|item| &item.entry).collect();
    let new_space = RailEntry::Space(photon_api::RoomId::new(NEW_SPACE));
    assert_eq!(entries, [&RailEntry::People, &RailEntry::Home, &new_space]);
    assert_eq!(listed(&core), [NEW], "the room is in no space now");
}
