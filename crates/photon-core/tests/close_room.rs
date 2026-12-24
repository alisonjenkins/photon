//! Closing the open room: nothing is shown or marked read, and it opens again as before.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::close_room::CloseRoomApi;
use photon_api::rooms::{RoomOpenState, RoomsApi};
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::TimelineApi;
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";

fn listed() -> (FakeCore, Session<SignedIn>) {
    let client = fake_client().with_room(room_summary(GAMES), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session)
}

fn open(core: &FakeCore, session: &Session<SignedIn>) {
    block_on(core.open_room(session, RoomId::new(GAMES))).expect("the room opens");
    core.show_room(Some(GAMES));
}

fn shown(core: &FakeCore) -> Option<String> {
    let timeline = core.timeline().snapshot();
    timeline.room.as_ref().map(ToString::to_string)
}

#[test]
fn a_closed_room_is_not_shown_and_opens_again() {
    let (core, session) = listed();
    assert_eq!(core.close_room(&session), None, "no room is open");
    open(&core, &session);
    assert_eq!(shown(&core).as_deref(), Some(GAMES));

    assert_eq!(core.close_room(&session), Some(RoomId::new(GAMES)));
    assert_eq!(shown(&core), None);
    assert_eq!(core.rooms().snapshot().open, RoomOpenState::Idle);
    assert_eq!(core.room_list().snapshot().len(), 1, "it is still listed");

    open(&core, &session);
    assert_eq!(shown(&core).as_deref(), Some(GAMES));
}

#[test]
fn a_room_closed_while_it_opens_stays_closed() {
    let (core, session) = listed();
    let opening = core.open_room(&session, RoomId::new(GAMES));
    assert!(core.close_room(&session).is_some());
    let _ = block_on(opening);
    assert_eq!(core.rooms().snapshot().open, RoomOpenState::Idle);
}
