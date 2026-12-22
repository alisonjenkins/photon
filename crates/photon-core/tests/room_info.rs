//! The open room's panel through the core (spec 021 T040), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::room_info::{RoomInfoApi, RoomInfoVm};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::RoomMember;
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{USER, block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";

fn listed() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_room(room_summary(PLANS), Vec::new())
        .with_members(
            GAMES,
            vec![RoomMember {
                user_id: USER.to_owned(),
                display_name: None,
                avatar: None,
                power_level: 100,
            }],
        );
    client.set_topic(GAMES, "Friday night");
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn panel(core: &FakeCore) -> RoomInfoVm {
    core.room_info()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("no panel is open"))
}

fn topic(core: &FakeCore) -> Option<String> {
    panel(core).topic.map(|topic| topic.to_string())
}

/// Open `room`'s panel and read it; whether it goes on being followed.
fn open(core: &FakeCore, session: &Session<SignedIn>, room: &str) -> bool {
    block_on(
        core.open_room_info(session, RoomId::new(room))
            .expect("the panel opens"),
    )
}

#[test]
fn the_panel_opens_with_the_rooms_name_and_the_read_fills_the_rest() {
    let (core, session, _) = listed();
    let read = core
        .open_room_info(&session, RoomId::new(GAMES))
        .expect("the panel opens");
    let opening = panel(&core);
    assert_eq!(&*opening.name, GAMES, "the list knows the name");
    assert!(opening.loading);
    assert_eq!(opening.encrypted, None, "not claimed before it is read");

    assert!(block_on(read));
    let read = panel(&core);
    assert!(!read.loading && !read.failed);
    assert_eq!(read.topic.as_deref(), Some("Friday night"));
    assert_eq!(read.encrypted, Some(false));
    assert_eq!(read.people, Some(1));
}

#[test]
fn a_change_to_the_room_reaches_the_open_panel() {
    let (core, session, client) = listed();
    assert!(open(&core, &session, GAMES));
    client.set_topic(GAMES, "Saturday");
    let next = core.follow_room_info().expect("the panel is followed");
    assert!(
        core.follow_room_info().is_none(),
        "the same panel is followed twice"
    );
    assert!(block_on(next));
    assert_eq!(topic(&core).as_deref(), Some("Saturday"));
    assert!(core.follow_room_info().is_some(), "it can be followed on");
}

#[test]
fn closing_the_panel_ends_the_wait_and_drops_a_late_answer() {
    let (core, session, client) = listed();
    let late = core
        .open_room_info(&session, RoomId::new(GAMES))
        .expect("the panel opens");
    core.close_room_info();
    assert!(!block_on(late), "a closed panel is not followed");
    assert!(core.room_info().snapshot().is_none());

    assert!(open(&core, &session, GAMES));
    client.set_topic(GAMES, "Saturday");
    let next = core.follow_room_info().expect("the panel is followed");
    core.close_room_info();
    assert!(!block_on(next));
    assert!(core.room_info().snapshot().is_none());
    assert!(core.follow_room_info().is_none());
}

#[test]
fn an_answer_for_the_last_room_does_not_reach_the_next_rooms_panel() {
    let (core, session, client) = listed();
    assert!(open(&core, &session, GAMES));
    client.set_topic(GAMES, "Saturday");
    let next = core.follow_room_info().expect("the panel is followed");
    assert!(open(&core, &session, PLANS));
    assert!(!block_on(next));
    assert_eq!(panel(&core).room, RoomId::new(PLANS));
    assert_eq!(topic(&core), None);
}

#[test]
fn a_failed_first_read_says_so_and_a_failed_follow_keeps_what_was_read() {
    let (core, session, client) = listed();
    client.fail_next(Operation::RoomDetails, "no");
    assert!(!open(&core, &session, GAMES));
    assert!(panel(&core).failed);
    assert!(core.follow_room_info().is_none(), "nothing to compare with");

    assert!(open(&core, &session, GAMES));
    client.fail_next(Operation::RoomDetails, "no");
    let next = core.follow_room_info().expect("the panel is followed");
    assert!(!block_on(next));
    assert!(!panel(&core).failed);
    assert_eq!(topic(&core).as_deref(), Some("Friday night"));
}

#[test]
fn a_room_that_is_not_listed_opens_nothing_and_signing_out_closes_the_panel() {
    let (core, session, _) = listed();
    let unknown = RoomId::new("!nowhere:example.org");
    assert!(core.open_room_info(&session, unknown).is_none());
    assert!(core.room_info().snapshot().is_none());

    assert!(open(&core, &session, GAMES));
    let _signing_out = core.sign_out(session);
    assert!(core.room_info().snapshot().is_none());
}
