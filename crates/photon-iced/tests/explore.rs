//! Browsing public rooms in the iced window (spec 021 T046), over the real core and its
//! in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_client::{FoundRoom, ListedRoom, RoomEntry};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::explore::ExploreMsg;
use photon_iced::menu::MenuMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

fn public(name: &str) -> ListedRoom {
    ListedRoom {
        room_id: format!("!{name}:example.org"),
        alias: Some(format!("#{name}:example.org")),
        name: Some(name.to_owned()),
        topic: None,
        avatar: None,
        people: 3,
        via: Vec::new(),
    }
}

fn browsing() -> Shell<FakeCore> {
    let gardens = FoundRoom {
        room_id: "!gardens:example.org".to_owned(),
        name: Some("gardens".to_owned()),
        topic: Some("What grows".to_owned()),
        avatar: None,
        people: 3,
        space: false,
        entry: RoomEntry::Open,
        requests: photon_client::JoinRequests::Closed,
        joined: false,
    };
    let client = client()
        .with_room(room("!general:example.org", "General"), Vec::new())
        .with_public_rooms(vec![public("games"), public("gardens")])
        .with_room_elsewhere("#gardens:example.org", gardens);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    // The row under the room list, then the card's heading.
    support::add_room(&mut shell, "Public rooms");
    shell
}

fn search(shell: &mut Shell<FakeCore>, query: &str) {
    send(shell, Message::Explore(ExploreMsg::Query(query.to_owned())));
    click(shell, "Search");
}

#[test]
fn a_room_is_searched_for_viewed_and_joined() {
    let mut shell = browsing();
    assert!(shows(&shell, "games") && shows(&shell, "gardens"));
    search(&mut shell, "gard");
    assert!(!shows(&shell, "games") && shows(&shell, "3 people"));

    click(&mut shell, "View");
    assert!(shows(&shell, "What grows"), "the join card did not open");
    click(&mut shell, "Join");
    let open = shell.gui().open_room_id();
    assert_eq!(
        open.map(photon_api::RoomId::as_str),
        Some("!gardens:example.org")
    );
    assert!(!shows(&shell, "View"), "the public rooms stayed open");
}

#[test]
fn cancelling_the_join_goes_back_to_the_rooms_and_escape_closes_them() {
    let mut shell = browsing();
    search(&mut shell, "gard");
    click(&mut shell, "View");
    click(&mut shell, "Cancel");
    assert!(shows(&shell, "View"), "the public rooms did not come back");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "View"), "the public rooms stayed open");
}

#[test]
fn a_search_that_finds_nothing_says_so() {
    let mut shell = browsing();
    search(&mut shell, "zebra");
    assert!(shows(&shell, "No public rooms were found."));
}

#[test]
fn a_spaces_other_rooms_open_from_its_room_list() {
    let mut club = room("!club:example.org", "Club");
    club.kind = photon_client::RoomKind::Space {
        children: Vec::new(),
    };
    let client = client()
        .with_room(club, Vec::new())
        .with_space_rooms("!club:example.org", vec![public("gardens"), public("ponds")]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Add or find a room");
    assert!(!shows(&shell, "More rooms in this space"), "Home is no space");
    send(&mut shell, Message::Menu(MenuMsg::Close));

    let club = photon_api::RoomId::new("!club:example.org");
    let club = photon_api::navigation::RailEntry::Space(club);
    send(&mut shell, Message::ShowRailEntry(club));
    support::add_room(&mut shell, "More rooms in this space");
    assert!(shows(&shell, "Rooms in Club") && shows(&shell, "gardens"));
    assert!(!shows(&shell, "Search"), "a space's rooms have no search");

    // Neither room is at its address, so both refuse and stay.
    click(&mut shell, "Join these 2 rooms");
    assert!(shows(
        &shell,
        "2 rooms could not be joined. They may need an invite."
    ));
    assert!(shows(&shell, "gardens"));
}
