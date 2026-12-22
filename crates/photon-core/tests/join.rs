//! Looking a room up by its address and joining it (spec 021 T045), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::join::{Entry, JoinApi, JoinFailure, JoinVm};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{FoundRoom, RoomEntry};
use photon_core::FakeCore;
use support::{block_on, fake_client, signed_in_core};

const GAMES: &str = "!games:other.org";
const ALIAS: &str = "#games:other.org";

fn games(entry: RoomEntry) -> FoundRoom {
    FoundRoom {
        room_id: GAMES.to_owned(),
        name: Some("Games".to_owned()),
        topic: Some("Friday night".to_owned()),
        avatar: None,
        people: 12,
        space: false,
        entry,
        joined: false,
    }
}

fn with(entry: RoomEntry) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client().with_room_elsewhere(ALIAS, games(entry));
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    (core, session, client)
}

fn card(core: &FakeCore) -> JoinVm {
    core.joining()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("the card is closed"))
}

fn look_up(core: &FakeCore, session: &Session<SignedIn>, address: &str) {
    block_on(core.look_up_room(session, address).expect("an address"));
}

#[test]
fn a_room_is_shown_before_it_is_joined_and_then_listed() {
    let (core, session, _) = with(RoomEntry::Open);
    let lookup = core.look_up_room(&session, ALIAS).expect("an address");
    assert!(card(&core).looking && !card(&core).can_join());
    block_on(lookup);
    let room = card(&core).room.expect("the room is found");
    assert_eq!((&*room.name, room.people), ("Games", 12));
    assert_eq!(room.entry, Entry::Open);

    let join = core.confirm_join(&session).expect("it can be joined");
    assert!(card(&core).joining);
    assert!(core.confirm_join(&session).is_none(), "joined twice");
    assert_eq!(block_on(join), Some(RoomId::new(GAMES)));
    assert!(core.joining().snapshot().is_none(), "the card stayed open");
    core.poll_room_list(&session);
    assert!(
        core.room_list()
            .snapshot()
            .iter()
            .any(|row| row.id == RoomId::new(GAMES))
    );
}

#[test]
fn text_that_is_no_address_is_refused_without_asking() {
    let (core, session, _) = with(RoomEntry::Open);
    core.open_join();
    assert_eq!(card(&core), JoinVm::default());
    assert!(core.look_up_room(&session, "games").is_none());
    assert_eq!(card(&core).failure, Some(JoinFailure::BadAddress));
    assert!(core.confirm_join(&session).is_none());
}

#[test]
fn an_unknown_room_says_so_and_may_still_be_tried() {
    let (core, session, _) = with(RoomEntry::Open);
    look_up(&core, &session, "#nothing:other.org");
    assert_eq!(card(&core).failure, Some(JoinFailure::NotFound));
    let join = core.confirm_join(&session).expect("it may be tried");
    assert_eq!(block_on(join), None);
    assert_eq!(card(&core).failure, Some(JoinFailure::JoinFailed));
    assert!(!card(&core).joining);
}

#[test]
fn a_server_that_says_invite_only_at_the_join_is_believed() {
    let (core, session, client) = with(RoomEntry::InviteOnly);
    client.fail_next(Operation::LookUpRoom, "no");
    look_up(&core, &session, ALIAS);
    assert_eq!(card(&core).failure, Some(JoinFailure::LookupFailed));
    let join = core.confirm_join(&session).expect("it may be tried");
    assert_eq!(block_on(join), None);
    assert_eq!(card(&core).failure, Some(JoinFailure::NotInvited));
}

#[test]
fn an_invite_only_room_is_not_asked_for_and_a_joined_one_just_opens() {
    let (core, session, _) = with(RoomEntry::InviteOnly);
    look_up(&core, &session, ALIAS);
    assert!(core.confirm_join(&session).is_none());

    let joined = FoundRoom {
        joined: true,
        ..games(RoomEntry::InviteOnly)
    };
    let client = fake_client().with_room_elsewhere(ALIAS, joined);
    let (core, session) = signed_in_core(&client);
    look_up(&core, &session, ALIAS);
    // The fake refuses to join an invite-only room, so asking would resolve `None`.
    let open = core.confirm_join(&session).expect("it opens");
    assert_eq!(block_on(open), Some(RoomId::new(GAMES)));
    assert!(core.joining().snapshot().is_none());
}

#[test]
fn an_answer_for_a_closed_card_or_an_older_address_is_dropped() {
    let (core, session, _) = with(RoomEntry::Open);
    let older = core.look_up_room(&session, ALIAS).expect("an address");
    let newer = core
        .look_up_room(&session, "#nothing:other.org")
        .expect("an address");
    block_on(older);
    assert!(card(&core).looking && card(&core).room.is_none());
    block_on(newer);
    assert_eq!(card(&core).failure, Some(JoinFailure::NotFound));

    let late = core.look_up_room(&session, ALIAS).expect("an address");
    core.close_join();
    block_on(late);
    assert!(core.joining().snapshot().is_none());
}

#[test]
fn a_join_whose_card_was_closed_still_resolves_and_leaves_a_new_card_alone() {
    let (core, session, _) = with(RoomEntry::Open);
    look_up(&core, &session, ALIAS);
    let join = core.confirm_join(&session).expect("it can be joined");
    core.close_join();
    core.open_join();
    assert_eq!(block_on(join), Some(RoomId::new(GAMES)));
    assert_eq!(card(&core), JoinVm::default());
}

#[test]
fn signing_out_closes_the_card() {
    let (core, session, _) = with(RoomEntry::Open);
    core.open_join();
    let _signing_out = core.sign_out(session);
    assert!(core.joining().snapshot().is_none());
}
