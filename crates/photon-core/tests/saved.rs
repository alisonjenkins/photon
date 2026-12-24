//! Messages saved for later, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::saved::SaveFailed;
use photon_api::saved::SavedApi;
use photon_api::saved::UNREADABLE_SAVED;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";

fn signed_in() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client()
        .with_room(
            room_summary(GAMES),
            vec![message_from_other("rules", "House rules\nBe kind")],
        )
        .with_room(room_summary(PLANS), Vec::new());
    let (core, session) = signed_in_core(&client);
    (core, session, client)
}

fn set(
    core: &FakeCore,
    session: &Session<SignedIn>,
    room: &str,
    event: &str,
    saved: bool,
) -> Result<(), SaveFailed> {
    block_on(core.set_saved(session, &RoomId::new(room), &EventId::new(event), saved))
}

fn texts(core: &FakeCore) -> Vec<String> {
    let vm = core.saved().snapshot();
    let rows = vm.rows.iter().flat_map(|rows| rows.iter());
    rows.map(|row| row.text.to_string()).collect()
}

#[test]
fn saved_messages_of_every_room_are_listed_the_newest_saved_first() {
    let (core, session, _) = signed_in();
    set(&core, &session, GAMES, "$rules", true).expect("saved");
    set(&core, &session, PLANS, "$gone", true).expect("saved");
    assert!(core.saved().snapshot().is_saved(&EventId::new("$rules")));

    let read = core.open_saved_list(&session);
    assert!(core.saved().snapshot().loading);
    block_on(read);
    assert_eq!(texts(&core), [UNREADABLE_SAVED, "House rules..."]);
    let vm = core.saved().snapshot();
    let last = vm.rows.as_ref().and_then(|rows| rows.last()).expect("a row");
    assert_eq!(last.room, RoomId::new(GAMES));
    assert!(last.from.contains(" in "), "{}", last.from);

    set(&core, &session, PLANS, "$gone", false).expect("taken off");
    assert_eq!(texts(&core), ["House rules..."]);
    core.close_saved_list();
    assert!(!core.saved().snapshot().open);
}

#[test]
fn what_was_saved_elsewhere_is_known_before_the_list_is_opened() {
    let (core, session, client) = signed_in();
    let id = photon_client::SavedRef {
        room_id: GAMES.to_owned(),
        event_id: "$rules".to_owned(),
    };
    block_on(client.set_saved(&id, true)).expect("saved");
    block_on(core.read_saved(&session));
    assert!(core.saved().snapshot().is_saved(&EventId::new("$rules")));
    assert!(core.saved().snapshot().rows.is_none());
}

#[test]
fn a_change_the_homeserver_refuses_is_said_and_changes_nothing() {
    let (core, session, client) = signed_in();
    client.fail_next(Operation::SetSaved, "server down");
    let refused = set(&core, &session, GAMES, "$rules", true);
    assert_eq!(refused, Err(SaveFailed::Refused));
    assert!(core.saved().snapshot().events.is_empty());
}

#[test]
fn a_list_that_is_not_read_says_so_and_reads_when_asked_again() {
    let (core, session, client) = signed_in();
    client.fail_next(Operation::Saved, "server down");
    block_on(core.open_saved_list(&session));
    assert!(core.saved().snapshot().failed);
    block_on(core.open_saved_list(&session));
    let vm = core.saved().snapshot();
    assert!(!vm.failed && vm.rows.is_some());
}

#[test]
fn a_read_that_a_change_overtook_does_not_bring_back_the_older_list() {
    let (core, session, _) = signed_in();
    set(&core, &session, GAMES, "$rules", true).expect("saved");
    let read = core.open_saved_list(&session);
    set(&core, &session, GAMES, "$rules", false).expect("taken off");
    block_on(read);
    assert!(texts(&core).is_empty());
    assert!(core.saved().snapshot().events.is_empty());
}

#[test]
fn a_saved_message_sent_in_the_clear_is_marked_as_the_chat_marks_it() {
    let mut clear = message_from_other("clear", "No secrets");
    if let ItemBody::Event(event) = &mut clear.body {
        event.decryption = Decryption::SentInClear;
    }
    let items = vec![message_from_other("rules", "House rules"), clear];
    let client = fake_client().with_room(room_summary(GAMES), items);
    let (core, session) = signed_in_core(&client);
    for event in ["$rules", "$clear"] {
        set(&core, &session, GAMES, event, true).expect("saved");
    }
    block_on(core.open_saved_list(&session));
    let vm = core.saved().snapshot();
    let rows = vm.rows.iter().flat_map(|rows| rows.iter());
    let marks: Vec<_> = rows.map(|row| row.trust).collect();
    assert_eq!(marks, [Some(TrustIssue::NotEncrypted), None]);
}
