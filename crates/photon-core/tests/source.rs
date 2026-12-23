//! Seeing a message's source, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::source::SourceApi;
use photon_api::source::SourceState;
use photon_api::timeline::TimelineApi;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";

fn opened() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let said = vec![message_from_other("a", "one"), message_from_other("b", "two")];
    let client = fake_client().with_room(support::room_summary(ROOM), said);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, session, client)
}

/// The message the card is about, and what it shows.
fn card(core: &FakeCore) -> Option<(String, SourceState)> {
    let card = core.source().snapshot().as_ref().clone()?;
    Some((card.event.to_string(), card.state))
}

fn has(card: Option<(String, SourceState)>, event: &str) -> bool {
    matches!(
        card,
        Some((about, SourceState::Ready { original, .. }))
            if about == event && original.contains(event)
    )
}

#[test]
fn the_card_waits_for_the_source_and_shows_it() {
    let (core, session, _client) = opened();
    let reading = core.open_source(&session, &EventId::new("$a"));
    assert_eq!(card(&core), Some(("$a".to_owned(), SourceState::Loading)));
    block_on(reading.expect("it is read"));
    assert!(has(card(&core), "$a"));
}

#[test]
fn a_source_that_cannot_be_read_says_so() {
    let (core, session, client) = opened();
    client.fail_next(Operation::Source, "gone");
    block_on(core.open_source(&session, &EventId::new("$a")).expect("it is read"));
    assert_eq!(card(&core), Some(("$a".to_owned(), SourceState::Failed)));
}

#[test]
fn a_late_answer_does_not_open_a_closed_card_or_replace_another() {
    let (core, session, _client) = opened();
    let a = core.open_source(&session, &EventId::new("$a")).expect("it is read");
    core.close_source();
    block_on(a);
    assert_eq!(card(&core), None);

    let a = core.open_source(&session, &EventId::new("$a")).expect("it is read");
    let b = core.open_source(&session, &EventId::new("$b")).expect("it is read");
    block_on(a);
    assert_eq!(card(&core), Some(("$b".to_owned(), SourceState::Loading)));
    block_on(b);
    assert!(has(card(&core), "$b"));
}

#[test]
fn signing_out_closes_the_card() {
    let (core, session, _client) = opened();
    drop(core.open_source(&session, &EventId::new("$a")));
    drop(block_on(core.sign_out(session)));
    assert_eq!(card(&core), None);
}
