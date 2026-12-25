//! Inviting someone from a room's panel (spec 021 T043), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::invite::{AlreadyThere, InviteApi, InviteFailure, InviteState};
use photon_api::room_info::RoomInfoApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_api::{RoomId, UserId};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";
const BOB: &str = "@bob:example.org";

fn opened(client: FakeClient) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = client.with_room(room_summary(GAMES), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    assert!(block_on(read.expect("the panel opens")));
    (core, session, client)
}

fn state(core: &FakeCore) -> InviteState {
    core.room_info()
        .snapshot()
        .as_ref()
        .as_ref()
        .map_or_else(|| panic!("no panel is open"), |panel| panel.invite.clone())
}

fn bob() -> UserId {
    UserId::new(BOB)
}

#[test]
fn someone_is_invited_once_and_the_panel_says_so() {
    let (core, session, client) = opened(fake_client());
    let invite = core.invite(&session, bob(), "").expect("it is sent");
    assert_eq!(state(&core), InviteState::Sending(bob()));
    assert!(core.invite(&session, bob(), "").is_none(), "sent twice at once");
    assert!(block_on(invite));
    assert_eq!(state(&core), InviteState::Sent(bob()));
    assert_eq!(client.invited(), [(GAMES.to_owned(), BOB.to_owned())]);

    let again = core.invite(&session, bob(), "").expect("it is asked");
    assert!(!block_on(again));
    let there = InviteState::Failed(bob(), InviteFailure::AlreadyThere);
    assert_eq!(state(&core), there);
}

#[test]
fn a_message_goes_along_unless_it_is_blank() {
    let (core, session, client) = opened(fake_client());
    for (who, message) in [("@a:example.org", " \n"), ("@b:example.org", " Come in! ")] {
        let invite = core.invite(&session, UserId::new(who), message);
        assert!(block_on(invite.expect("it is sent")));
    }
    assert_eq!(client.invite_messages(), [None, Some("Come in!".to_owned())]);
}

#[test]
fn without_the_power_nothing_is_sent() {
    let (core, session, client) = opened(fake_client().without_inviting(GAMES));
    assert!(core.invite(&session, bob(), "").is_none());
    let refused = InviteState::Failed(bob(), InviteFailure::NotAllowed);
    assert_eq!(state(&core), refused);
    assert!(client.invited().is_empty());
}

#[test]
fn a_failed_invite_is_said_and_can_be_tried_again() {
    let (core, session, client) = opened(fake_client());
    client.fail_next(Operation::InviteUser, "no");
    assert!(!block_on(core.invite(&session, bob(), "").expect("it is sent")));
    let failed = InviteState::Failed(bob(), InviteFailure::Failed);
    assert_eq!(state(&core), failed);
    assert!(block_on(core.invite(&session, bob(), "").expect("it is sent")));
}

#[test]
fn an_answer_for_a_closed_panel_does_not_reach_the_next() {
    let (core, session, _) = opened(fake_client());
    let invite = core.invite(&session, bob(), "").expect("it is sent");
    core.close_room_info();
    assert!(core.invite(&session, bob(), "").is_none(), "no panel is open");
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    block_on(read.expect("the panel opens"));
    block_on(invite);
    assert_eq!(state(&core), InviteState::Idle);
}

#[test]
fn the_panel_knows_who_is_there_already() {
    let member = photon_client::RoomMember {
        user_id: BOB.to_owned(),
        display_name: None,
        avatar: None,
        power_level: 0,
    };
    let (core, session, _) = opened(fake_client().with_members(GAMES, vec![member]));
    let eve = UserId::new("@eve:example.org");
    assert!(block_on(core.invite(&session, eve.clone(), "").expect("it is sent")));
    block_on(core.read_who_is_there(&session).expect("the room is read"));

    let panel = core.room_info().snapshot();
    let there = &panel.as_ref().as_ref().expect("the panel is open").there;
    assert_eq!(there.get(&bob()), Some(&AlreadyThere::Joined));
    assert_eq!(there.get(&eve), Some(&AlreadyThere::Invited));
    assert_eq!(there.len(), 2);

    core.close_room_info();
    assert!(core.read_who_is_there(&session).is_none(), "no panel is open");
}
