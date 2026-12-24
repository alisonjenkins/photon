//! Answering people who ask to join a room, from its panel (spec 021 R13), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::join_requests::{Answer, JoinRequestsApi, JoinRequestsVm};
use photon_api::room_info::RoomInfoApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_api::{RoomId, UserId};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{JoinRequest, Moderation, RoomPowers};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";
const BOB: &str = "@bob:example.org";
const CAROL: &str = "@carol:example.org";

fn asks(user_id: &str, name: Option<&str>, reason: Option<&str>) -> JoinRequest {
    JoinRequest {
        user_id: user_id.to_owned(),
        display_name: name.map(ToOwned::to_owned),
        avatar: None,
        reason: reason.map(ToOwned::to_owned),
    }
}

/// The panel of [`GAMES`] is open; Bob and Carol ask to join it.
fn opened(moderate: bool) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let mut room = room_summary(GAMES);
    room.powers = RoomPowers {
        moderate,
        ..RoomPowers::default()
    };
    let client = fake_client().with_room(room, Vec::new());
    client.set_asking(
        GAMES,
        vec![
            asks(BOB, Some("Bob"), Some("I play\n\n  chess")),
            asks(CAROL, Some("  "), None),
        ],
    );
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    assert!(block_on(read.expect("the panel opens")));
    (core, session, client)
}

fn shown(core: &FakeCore) -> JoinRequestsVm {
    let panel = core.room_info().snapshot();
    let panel = panel.as_ref().as_ref();
    panel
        .unwrap_or_else(|| panic!("no panel is open"))
        .requests
        .clone()
}

#[test]
fn who_asks_is_shown_with_what_they_said() {
    let (core, _, _) = opened(true);
    let people = shown(&core).people;
    let lines: Vec<_> = people
        .iter()
        .map(|person| (&*person.name, person.reason.as_deref()))
        .collect();
    assert_eq!(lines, [("Bob", Some("I play chess")), (CAROL, None)]);
}

#[test]
fn one_is_let_in_and_the_other_refused() {
    let (core, session, client) = opened(true);
    let bob = UserId::new(BOB);
    let carol = UserId::new(CAROL);
    let answer = core
        .answer_request(&session, &bob, Answer::LetIn)
        .expect("it is sent");
    assert_eq!(shown(&core).answering, Some(bob.clone()));
    assert!(
        core.answer_request(&session, &carol, Answer::Refuse)
            .is_none(),
        "two answers at once"
    );
    block_on(answer);
    assert_eq!(client.invited(), [(GAMES.to_owned(), BOB.to_owned())]);
    assert_eq!(shown(&core).people.len(), 1);
    assert!(
        core.answer_request(&session, &bob, Answer::LetIn).is_none(),
        "Bob no longer asks"
    );

    let answer = core.answer_request(&session, &carol, Answer::Refuse);
    block_on(answer.expect("it is sent"));
    let refused = (
        GAMES.to_owned(),
        CAROL.to_owned(),
        Moderation::Remove { reason: None },
    );
    assert_eq!(client.moderated(), [refused]);
    assert_eq!(
        shown(&core),
        JoinRequestsVm {
            may_refuse: true,
            ..JoinRequestsVm::default()
        }
    );
}

#[test]
fn refusing_takes_the_power_to_remove() {
    let (core, session, client) = opened(false);
    let refuse = core.answer_request(&session, &UserId::new(BOB), Answer::Refuse);
    assert!(refuse.is_none());
    assert!(client.moderated().is_empty());
}

#[test]
fn an_answer_that_fails_is_said_and_leaves_the_request() {
    let (core, session, client) = opened(true);
    client.fail_next(Operation::InviteUser, "no");
    let bob = UserId::new(BOB);
    let answer = core.answer_request(&session, &bob, Answer::LetIn);
    block_on(answer.expect("it is sent"));
    let now = shown(&core);
    assert!(now.failed && now.answering.is_none() && now.people.len() == 2);
    let answer = core.answer_request(&session, &bob, Answer::LetIn);
    block_on(answer.expect("it is sent again"));
    assert!(!shown(&core).failed);
}
