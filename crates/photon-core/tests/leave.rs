//! What leaving a room does to the rest of the core (spec 021 T041), over the fake client.
//! The card itself is checked by the contract (`rooms.rs`) and in `src/leave.rs`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::leave::LeaveApi;
use photon_api::leave::LeaveWarning;
use photon_api::members::MembersApi;
use photon_api::room_info::RoomInfoApi;
use photon_api::rooms::{RoomOpenState, RoomsApi, RoomsFailure};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::timeline::TimelineApi;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";

fn in_games() -> (FakeCore, Session<SignedIn>, photon_client::fake::FakeClient) {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_room(room_summary(PLANS), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    show(&core, &session, GAMES);
    (core, session, client)
}

fn show(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    core.show_room(Some(room));
    block_on(core.open_room(session, RoomId::new(room))).expect("the room opens");
}

fn checked(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    let check = core
        .ask_leave(session, RoomId::new(room))
        .expect("the card opens");
    block_on(check);
}

fn rows(core: &FakeCore) -> Vec<(String, u32)> {
    core.room_list()
        .snapshot()
        .iter()
        .map(|row| (row.id.to_string(), row.order_key))
        .collect()
}

#[test]
fn leaving_the_open_room_closes_its_timeline_and_member_list_before_sync_says_so() {
    let (core, session, _) = in_games();
    let read = core.open_members(&session, RoomId::new(GAMES));
    block_on(read.expect("the members are read"));
    checked(&core, &session, GAMES);
    block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");

    // No poll of the list here: the rows moved on their own.
    assert_eq!(rows(&core), [(PLANS.to_owned(), 0)]);
    assert_eq!(core.timeline().snapshot().room, None);
    assert!(core.members().snapshot().is_none());

    core.poll_room_list(&session);
    assert_eq!(rows(&core), [(PLANS.to_owned(), 0)]);
}

#[test]
fn leaving_a_room_closes_its_panel_and_no_other() {
    let (core, session, _) = in_games();
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    block_on(read.expect("the details are read"));
    checked(&core, &session, PLANS);
    block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");
    assert!(core.room_info().snapshot().is_some(), "another room's went");

    checked(&core, &session, GAMES);
    block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");
    assert!(core.room_info().snapshot().is_none(), "the panel stayed");
}

#[test]
fn the_homeserver_is_asked_only_when_the_leave_runs() {
    let (core, session, _) = in_games();
    checked(&core, &session, GAMES);
    let leave = core.confirm_leave(&session).expect("it leaves");
    assert!(!core.port().requests().contains(&"leave_room"));
    block_on(leave).expect("left");
    assert!(core.port().requests().contains(&"leave_room"));
}

#[test]
fn leaving_another_room_leaves_the_open_one_alone() {
    let (core, session, _) = in_games();
    let read = core.open_members(&session, RoomId::new(GAMES));
    block_on(read.expect("the members are read"));
    checked(&core, &session, PLANS);
    block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");

    let games = RoomId::new(GAMES);
    assert_eq!(core.timeline().snapshot().room.as_ref(), Some(&games));
    assert!(core.members().snapshot().is_some());
    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Open { room: games }
    );
}

#[test]
fn a_refused_leave_keeps_the_room_and_says_why_on_the_card() {
    let (core, session, client) = in_games();
    client.fail_next(Operation::LeaveRoom, "down");
    checked(&core, &session, GAMES);
    let refused = block_on(core.confirm_leave(&session).expect("it asks"));
    let failure = RoomsFailure::Failed {
        operation: "Leaving the room",
    };
    assert_eq!(refused, Err(failure.clone()));
    let card = core.leaving().snapshot();
    let card = card.as_ref().as_ref().expect("the card stays");
    assert_eq!(card.failure, Some(failure));
    assert!(!card.busy);
    assert_eq!(rows(&core).len(), 2);
    assert_eq!(
        core.timeline().snapshot().room,
        Some(RoomId::new(GAMES)),
        "the room closed"
    );
}

#[test]
fn signing_out_closes_the_card() {
    let (core, session, _) = in_games();
    checked(&core, &session, GAMES);
    drop(core.sign_out(session));
    assert!(core.leaving().snapshot().is_none());
}

fn member(user: &str, name: Option<&str>, power_level: i64) -> photon_client::RoomMember {
    photon_client::RoomMember {
        user_id: user.to_owned(),
        display_name: name.map(ToOwned::to_owned),
        avatar: None,
        power_level,
    }
}

fn card(core: &FakeCore) -> photon_api::leave::LeaveVm {
    let card = core.leaving().snapshot();
    card.as_ref().clone().expect("the card is open")
}

#[test]
fn the_only_admin_can_make_someone_else_one_and_then_leave() {
    let (core, session, client) = in_games();
    let own = session.user().user_id.to_string();
    let people = vec![
        member(&own, None, 100),
        member("@zed:example.org", None, 0),
        member("@bob:example.org", Some(" Bob\n"), 0),
        member("@mod:example.org", Some("Moderator"), 50),
    ];
    let client = client.with_members(GAMES, people);
    checked(&core, &session, GAMES);
    let names: Vec<String> = card(&core)
        .heirs
        .iter()
        .map(|heir| heir.name.to_string())
        .collect();
    assert_eq!(names, ["Moderator", "@zed:example.org", "Bob"]);

    let bob = UserId::new("@bob:example.org");
    client.fail_next(Operation::Moderate, "down");
    block_on(core.hand_over(&session, &bob).expect("it asks"));
    assert_eq!(card(&core).warning, Some(LeaveWarning::LastAdmin));
    assert!(card(&core).failure.is_some());

    let asked = core.hand_over(&session, &bob).expect("it asks again");
    assert!(core.confirm_leave(&session).is_none(), "it left meanwhile");
    block_on(asked);
    let done = card(&core);
    let admin = done.new_admin.expect("someone was made one");
    assert_eq!((&*admin.name, &admin.user), ("Bob", &bob));
    assert_eq!((done.warning, done.failure.is_none()), (None, true));
    assert!(core.hand_over(&session, &bob).is_none(), "it asks for more");
    block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");
}

#[test]
fn nobody_is_offered_when_another_admin_stays() {
    let (core, session, client) = in_games();
    let own = session.user().user_id.to_string();
    let _client = client.with_members(
        GAMES,
        vec![
            member(&own, None, 100),
            member("@bob:example.org", Some("Bob"), 100),
        ],
    );
    checked(&core, &session, GAMES);
    assert!(card(&core).heirs.is_empty());
    let bob = UserId::new("@bob:example.org");
    assert!(core.hand_over(&session, &bob).is_none());
}
