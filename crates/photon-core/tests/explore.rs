//! Browsing the homeserver's public rooms (spec 021 T046), over the fake client, which gives
//! two rooms to a page.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod support;

use photon_api::explore::{ExploreApi, ExploreVm, JoinRun};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::{FoundRoom, ListedRoom, RoomEntry};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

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

fn with_directory() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let nameless = ListedRoom {
        name: None,
        ..public("quiet")
    };
    let client = fake_client()
        .with_room(room_summary("!games:example.org"), Vec::new())
        .with_public_rooms(vec![public("games"), public("gardens"), nameless]);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn list(core: &FakeCore) -> ExploreVm {
    core.exploring()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("the list is closed"))
}

fn names(core: &FakeCore) -> Vec<String> {
    list(core)
        .rooms
        .iter()
        .map(|room| room.name.to_string())
        .collect()
}

#[test]
fn rooms_come_a_page_at_a_time_and_say_which_are_joined() {
    let (core, session, _) = with_directory();
    let first = core.browse_rooms(&session, "");
    assert!(list(&core).loading && list(&core).rooms.is_empty());
    assert!(core.more_rooms(&session).is_none(), "a page is on its way");
    block_on(first);
    assert_eq!(names(&core), ["games", "gardens"]);
    assert!(list(&core).rooms[0].joined && !list(&core).rooms[1].joined);
    assert!(list(&core).more);

    block_on(core.more_rooms(&session).expect("there is more"));
    // A room with no name goes by its address.
    assert_eq!(names(&core), ["games", "gardens", "#quiet:example.org"]);
    assert!(!list(&core).more);
    assert!(core.more_rooms(&session).is_none());
}

#[test]
fn a_new_search_replaces_the_rooms_and_drops_the_older_page() {
    let (core, session, _) = with_directory();
    let older = core.browse_rooms(&session, "");
    let newer = core.browse_rooms(&session, " Gard ");
    block_on(older);
    assert!(list(&core).loading && list(&core).rooms.is_empty());
    block_on(newer);
    assert_eq!(names(&core), ["gardens"]);
}

#[test]
fn a_page_that_failed_keeps_the_rooms_and_can_be_asked_for_again() {
    let (core, session, client) = with_directory();
    block_on(core.browse_rooms(&session, ""));
    client.fail_next(Operation::PublicRooms, "no");
    block_on(core.more_rooms(&session).expect("there is more"));
    assert!(list(&core).failed);
    assert_eq!(names(&core).len(), 2);

    block_on(core.more_rooms(&session).expect("it is asked again"));
    assert!(!list(&core).failed);
    assert_eq!(names(&core).len(), 3);
}

#[test]
fn a_failed_first_page_can_be_asked_for_again() {
    let (core, session, client) = with_directory();
    client.fail_next(Operation::PublicRooms, "no");
    block_on(core.browse_rooms(&session, "gard"));
    assert!(list(&core).failed && !list(&core).more);
    block_on(core.more_rooms(&session).expect("it is asked again"));
    assert_eq!(names(&core), ["gardens"]);
}

#[test]
fn closing_or_signing_out_drops_a_page_on_its_way() {
    let (core, session, _) = with_directory();
    let late = core.browse_rooms(&session, "");
    core.close_explore();
    block_on(late);
    assert!(core.exploring().snapshot().is_none());

    block_on(core.browse_rooms(&session, ""));
    let _signing_out = core.sign_out(session);
    assert!(core.exploring().snapshot().is_none());
}

const CLUB: &str = "!club:example.org";

#[test]
fn a_space_lists_the_rooms_the_account_is_not_in_with_the_servers_to_join_them_through() {
    let far = ListedRoom {
        via: vec!["far.org".to_owned()],
        ..public("far")
    };
    let mut club = room_summary(CLUB);
    club.kind = photon_client::RoomKind::Space {
        children: Vec::new(),
    };
    club.display_name = "Club".to_owned();
    let client = fake_client()
        .with_room(room_summary("!games:example.org"), Vec::new())
        .with_room(club, Vec::new())
        .with_space_rooms(CLUB, vec![public("games"), far, public("near")]);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);

    let games = photon_api::RoomId::new("!games:example.org");
    assert!(core.explore_space(&session, games).is_none(), "not a space");

    let read = core.explore_space(&session, photon_api::RoomId::new(CLUB));
    block_on(read.expect("the space is listed"));
    assert_eq!(list(&core).space.as_deref(), Some("Club"));
    assert_eq!(names(&core), ["far"]);
    assert_eq!(
        &*list(&core).rooms[0].address,
        "https://matrix.to/#/!far:example.org?via=far.org"
    );
    block_on(core.more_rooms(&session).expect("there is more"));
    assert_eq!(names(&core), ["far", "near"]);
    assert_eq!(&*list(&core).rooms[1].address, "#near:example.org");
}

/// The list of a space with three rooms the account is not in: two that anyone may join, and
/// one that needs an invite. The space itself is listed too, two rooms to a page.
fn exploring_club() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let mut club = room_summary(CLUB);
    club.kind = photon_client::RoomKind::Space {
        children: Vec::new(),
    };
    let elsewhere = |name: &str, entry| FoundRoom {
        room_id: format!("!{name}:example.org"),
        name: Some(name.to_owned()),
        topic: None,
        avatar: None,
        people: 3,
        space: false,
        entry,
        requests: photon_client::JoinRequests::Closed,
        joined: false,
    };
    let names = ["one", "secret", "two"];
    let client = names
        .iter()
        .fold(fake_client().with_room(club, Vec::new()), |client, name| {
            let entry = if *name == "secret" {
                RoomEntry::InviteOnly
            } else {
                RoomEntry::Open
            };
            client.with_room_elsewhere(&format!("#{name}:example.org"), elsewhere(name, entry))
        })
        .with_space_rooms(CLUB, names.map(public).to_vec());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.explore_space(&session, photon_api::RoomId::new(CLUB));
    block_on(read.expect("the space is listed"));
    block_on(core.more_rooms(&session).expect("there is more"));
    (core, session, client)
}

#[test]
fn every_room_of_a_space_is_joined_and_those_that_refuse_stay() {
    let (core, session, _client) = exploring_club();
    assert_eq!(list(&core).joinable(), 3);
    let joining = core.join_listed(&session).expect("there are rooms to join");
    assert_eq!(list(&core).joining, Some(JoinRun { done: 0, of: 3 }));
    assert!(core.join_listed(&session).is_none(), "it runs already");

    block_on(joining);
    assert_eq!(names(&core), ["secret"]);
    assert_eq!((list(&core).joining, list(&core).refused), (None, 1));
    core.poll_room_list(&session);
    let rows = core.room_list().snapshot();
    let joined = |id: &str| rows.iter().any(|row| row.id.as_str() == id);
    assert!(joined("!one:example.org") && joined("!two:example.org"));
}

#[test]
fn closing_the_list_stops_joining_its_rooms() {
    let (core, session, _client) = exploring_club();
    let joining = core.join_listed(&session).expect("there are rooms to join");
    core.close_explore();
    block_on(joining);
    core.poll_room_list(&session);
    let rows = core.room_list().snapshot();
    let two = rows.iter().any(|row| row.id.as_str() == "!two:example.org");
    assert!(!two, "it went on after the list closed");
    assert!(core.exploring().snapshot().is_none());
}

#[test]
fn public_rooms_are_not_joined_all_at_once() {
    let (core, session, _) = with_directory();
    block_on(core.browse_rooms(&session, ""));
    assert_eq!(list(&core).joinable(), 0);
    assert!(core.join_listed(&session).is_none());
}
