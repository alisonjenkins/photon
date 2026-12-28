//! The spaces rail and the People list: which rooms each rail entry shows, its unread badge and
//! heading, and how the rail moves.
#![cfg(feature = "fake")]
#![allow(clippy::indexing_slicing)]

use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_api::RoomId;
use photon_api::rooms::RoomRow;
use photon_core::rail::{
    RailEntry, RoomTree, rail_moved,
};

fn summary(id: &str, name: &str, kind: RoomKind, unread: u64, highlights: u64) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: unread,
            highlights,
        },
        membership: Membership::Joined,
        kind,
    }
}

fn space(id: &str, name: &str, children: &[&str]) -> RoomSummary {
    let children = children.iter().map(|c| (*c).to_owned()).collect();
    summary(id, name, RoomKind::Space { children }, 0, 0)
}

/// A workspace space holding a team room and a subspace with a design room; a lone room in
/// no space; and two direct messages.
fn rooms() -> Vec<RoomSummary> {
    vec![
        summary("!lone", "Lone", RoomKind::Room, 1, 0),
        space("!work", "Work", &["!team", "!sub"]),
        summary("!team", "Team", RoomKind::Room, 2, 1),
        space("!sub", "Design space", &["!design", "!work"]),
        summary("!design", "Design", RoomKind::Room, 4, 0),
        summary("!ana", "Ana", RoomKind::Direct, 3, 3),
        summary("!bo", "Bo", RoomKind::Direct, 0, 0),
    ]
}

/// The fixture as the core shows it to the GUI.
fn rows() -> Vec<RoomRow> {
    rooms().iter().map(row).collect()
}

fn row(room: &RoomSummary) -> RoomRow {
    photon_core::row_of(room)
}

fn ids(rooms: Vec<&RoomRow>) -> Vec<&str> {
    rooms.into_iter().map(|r| r.id.as_str()).collect()
}

#[test]
fn the_rail_lists_people_home_then_top_level_spaces() {
    let rooms = rows();
    // "!sub" is a child of "!work", so it has no entry of its own, even though the two
    // spaces name each other.
    assert_eq!(
        RoomTree::of(&rooms).entries(),
        [
            RailEntry::People,
            RailEntry::Home,
            RailEntry::Space(RoomId::new("!work"))
        ]
    );
}

#[test]
fn people_shows_only_direct_messages() {
    let rooms = rows();
    assert_eq!(
        ids(RoomTree::of(&rooms).visible(&RailEntry::People)),
        ["!ana", "!bo"]
    );
}

#[test]
fn home_shows_rooms_in_no_space_and_no_direct_messages() {
    let rooms = rows();
    assert_eq!(ids(RoomTree::of(&rooms).visible(&RailEntry::Home)), ["!lone"]);
}

#[test]
fn a_space_shows_its_rooms_and_its_subspaces_rooms_but_no_spaces() {
    let rooms = rows();
    let work = RailEntry::Space(RoomId::new("!work"));
    assert_eq!(ids(RoomTree::of(&rooms).visible(&work)), ["!team", "!design"]);
}

#[test]
fn a_space_with_a_child_not_joined_shows_only_what_is_joined() {
    let rooms = vec![row(&space("!s", "S", &["!unknown"]))];
    let entry = RailEntry::Space(RoomId::new("!s"));
    assert!(RoomTree::of(&rooms).visible(&entry).is_empty());
}

#[test]
fn the_badge_sums_the_unread_rooms_of_an_entry() {
    let rooms = rows();
    let work = RoomTree::of(&rooms).unread(&RailEntry::Space(RoomId::new("!work")));
    assert_eq!((work.count, work.mentioned, work.unread), (6, true, true));
    let people = RoomTree::of(&rooms).unread(&RailEntry::People);
    assert_eq!((people.count, people.mentioned), (3, true));
    let home = RoomTree::of(&rooms).unread(&RailEntry::Home);
    assert_eq!((home.count, home.mentioned), (1, false));
}

#[test]
fn the_heading_names_the_entry() {
    let rooms = rows();
    assert_eq!(&*RoomTree::of(&rooms).title(&RailEntry::People), "People");
    assert_eq!(&*RoomTree::of(&rooms).title(&RailEntry::Home), "Home");
    assert_eq!(
        &*RoomTree::of(&rooms).title(&RailEntry::Space(RoomId::new("!work"))),
        "Work"
    );
}

#[test]
fn the_rail_moves_one_step_and_stops_at_the_ends() {
    let entries = RoomTree::of(&rows()).entries();
    let work = RailEntry::Space(RoomId::new("!work"));
    assert_eq!(rail_moved(&entries, &RailEntry::Home, true), work);
    assert_eq!(rail_moved(&entries, &work, true), work);
    assert_eq!(
        rail_moved(&entries, &RailEntry::Home, false),
        RailEntry::People
    );
    assert_eq!(
        rail_moved(&entries, &RailEntry::People, false),
        RailEntry::People
    );
    let gone = RailEntry::Space(RoomId::new("!gone"));
    assert_eq!(rail_moved(&entries, &gone, true), RailEntry::Home);
}
