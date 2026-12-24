//! Adding, removing and ordering the rooms of a space (spec 021 R12), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_api::space_rooms::{SpaceChange, SpaceRoomsApi, SpaceRoomsVm};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{RoomKind, SpaceChild, SpaceChildren};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const WORK: &str = "!work:example.org";

fn id(name: &str) -> RoomId {
    RoomId::new(format!("!{name}:example.org"))
}

fn child(name: &str, order: Option<&str>) -> SpaceChild {
    SpaceChild {
        room_id: id(name).to_string(),
        name: Some(name.to_owned()),
        avatar: None,
        order: order.map(ToOwned::to_owned),
        joined: true,
    }
}

/// The list of Work's rooms is open: a, b and c, which nobody ordered.
fn opened(may_change: bool) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let mut client = fake_client();
    for name in ["a", "b", "c", "garden", "chat"] {
        let mut room = room_summary(id(name).as_str());
        name.clone_into(&mut room.display_name);
        if name == "chat" {
            room.kind = RoomKind::Direct;
        }
        client = client.with_room(room, Vec::new());
    }
    let mut work = room_summary(WORK);
    work.kind = RoomKind::Space {
        children: Vec::new(),
    };
    let client = client.with_room(work, Vec::new());
    client.set_space_children(
        WORK,
        SpaceChildren {
            children: ["a", "b", "c"].map(|name| child(name, None)).to_vec(),
            may_change,
        },
    );
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_space_rooms(&session, RoomId::new(WORK));
    block_on(read.expect("Work is a space"));
    (core, session, client)
}

fn list(core: &FakeCore) -> SpaceRoomsVm {
    let list = core.space_rooms().snapshot();
    let list = list.as_ref().clone();
    list.unwrap_or_else(|| panic!("the list is closed"))
}

fn names(core: &FakeCore) -> Vec<String> {
    let list = list(core);
    list.rooms.iter().map(|room| room.name.to_string()).collect()
}

/// What the homeserver holds now, as another account would read it.
fn held(client: &FakeClient) -> Vec<String> {
    let read = block_on(client.space_children(WORK)).expect("Work has rooms");
    read.children
        .into_iter()
        .filter_map(|child| child.name)
        .collect()
}

fn change(core: &FakeCore, session: &Session<SignedIn>, change: SpaceChange) {
    block_on(core.change_space(session, change).expect("it is sent"));
    assert!(!list(core).saving && !list(core).save_failed);
}

#[test]
fn a_room_moves_and_everyone_sees_the_new_order() {
    let (core, session, client) = opened(true);
    change(&core, &session, SpaceChange::Down(id("a")));
    assert_eq!(names(&core), ["b", "a", "c"]);
    assert_eq!(held(&client), ["b", "a", "c"]);
    change(&core, &session, SpaceChange::Up(id("c")));
    change(&core, &session, SpaceChange::Up(id("c")));
    assert_eq!(names(&core), ["c", "b", "a"]);
    assert_eq!(held(&client), ["c", "b", "a"]);
    for edge in [SpaceChange::Up(id("c")), SpaceChange::Down(id("a"))] {
        assert!(core.change_space(&session, edge).is_none());
    }
}

#[test]
fn a_room_is_added_last_and_removed() {
    let (core, session, client) = opened(true);
    change(&core, &session, SpaceChange::Up(id("c")));
    change(&core, &session, SpaceChange::Add(id("garden")));
    assert_eq!(names(&core), ["a", "c", "b", "garden"]);
    assert_eq!(held(&client), ["a", "c", "b", "garden"]);
    change(&core, &session, SpaceChange::Remove(id("a")));
    assert_eq!(names(&core), ["c", "b", "garden"]);
    assert_eq!(held(&client), ["c", "b", "garden"]);
}

#[test]
fn rooms_to_add_leave_out_chats_and_the_rooms_it_holds() {
    let (core, session, _) = opened(true);
    let found = |query: &str| -> Vec<String> {
        let found = core.rooms_to_add(query);
        found.iter().map(|room| room.name.to_string()).collect()
    };
    assert_eq!(found(""), ["garden"]);
    assert_eq!(found(" GARD "), ["garden"]);
    assert!(found("a chat").is_empty());
    for refused in ["a", "chat", "elsewhere"] {
        let add = SpaceChange::Add(id(refused));
        assert!(core.change_space(&session, add).is_none(), "{refused}");
    }
}

#[test]
fn an_account_without_the_power_only_looks() {
    let (core, session, _) = opened(false);
    assert_eq!(names(&core), ["a", "b", "c"]);
    let remove = SpaceChange::Remove(id("a"));
    assert!(core.change_space(&session, remove).is_none());
}

#[test]
fn a_change_that_fails_is_said_and_shows_what_the_space_holds() {
    let (core, session, client) = opened(true);
    client.fail_next(Operation::EditSpaceChild, "no");
    let remove = core.change_space(&session, SpaceChange::Remove(id("a")));
    assert!(list(&core).saving);
    let second = core.change_space(&session, SpaceChange::Remove(id("b")));
    assert!(second.is_none(), "one change at a time");
    block_on(remove.expect("it is sent"));
    assert!(list(&core).save_failed && !list(&core).saving);
    assert_eq!(names(&core), ["a", "b", "c"]);
}

#[test]
fn an_answer_for_a_closed_list_is_dropped() {
    let (core, session, client) = opened(true);
    let remove = core.change_space(&session, SpaceChange::Remove(id("a")));
    core.close_space_rooms();
    block_on(remove.expect("it is sent"));
    assert!(core.space_rooms().snapshot().is_none());
    client.fail_next(Operation::SpaceChildren, "no");
    let read = core.open_space_rooms(&session, RoomId::new(WORK));
    block_on(read.expect("Work is a space"));
    assert!(list(&core).failed);
}
