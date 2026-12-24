//! Deleting several messages at once.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

mod support;

use photon_api::EventId;
use photon_api::delete_several::DeleteSeveralApi as _;
use photon_api::delete_several::SomeNotDeleted;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi as _;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort as _;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::own_message;
use support::room_summary;

const ROOM: &str = "!room:example.org";

/// Two messages of one's own, with one of someone else's between them.
fn opened() -> (FakeCore, FakeClient, Session<SignedIn>, Vec<EventId>) {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let said = vec![
        own_message("first", "one"),
        message_from_other("theirs", "two"),
        own_message("last", "three"),
    ];
    let _ = client.clone().with_room(room_summary(ROOM), said);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let shown = core.timeline().snapshot();
    let events = shown.rows.iter().filter_map(|row| row.event_id.clone());
    let events: Vec<_> = events.collect();
    assert_eq!(events.len(), 3);
    (core, client, session, events)
}

#[test]
fn only_those_the_user_may_delete_go_with_the_reason() {
    let (core, client, session, events) = opened();
    let own = [&events[0], &events[2]].map(Clone::clone);
    assert_eq!(core.deletable(&events), own);
    let deleted = block_on(core.delete_several(&session, &events, " too much "));
    assert_eq!(deleted, Ok(()));
    let reason = Some("too much".to_owned());
    let asked = own.map(|event| (event.to_string(), reason.clone()));
    assert_eq!(client.delete_reasons(), asked);
}

#[test]
fn one_that_is_refused_does_not_stop_the_rest() {
    let (core, client, session, events) = opened();
    client.fail_next(Operation::Redact, "no");
    let deleted = block_on(core.delete_several(&session, &events, ""));
    assert_eq!(deleted, Err(SomeNotDeleted::Messages));
    assert_eq!(client.delete_reasons(), [(events[2].to_string(), None)]);
}

#[test]
fn edits_that_are_left_are_said_unless_a_message_is_left_too() {
    let (core, client, session, events) = opened();
    client.keep_next_edits();
    let deleted = block_on(core.delete_several(&session, &events, ""));
    assert_eq!(deleted, Err(SomeNotDeleted::Edits));

    let (core, client, session, events) = opened();
    client.fail_next(Operation::Redact, "no");
    client.keep_next_edits();
    let deleted = block_on(core.delete_several(&session, &events, ""));
    assert_eq!(deleted, Err(SomeNotDeleted::Messages));
}

#[test]
fn nothing_picked_deletes_nothing() {
    let (core, client, session, _) = opened();
    assert!(core.deletable(&[]).is_empty());
    assert_eq!(block_on(core.delete_several(&session, &[], "")), Ok(()));
    assert!(client.delete_reasons().is_empty());
}
