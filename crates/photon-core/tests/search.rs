//! Searching messages through `SearchApi`: what is asked of the port and when, and what ends a
//! search.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::search::SearchApi;
use photon_api::search::SearchScope;
use photon_api::search::SearchVm;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

/// `ROOM`, which is open, with four messages about tea, and `OTHER` with one.
fn subject() -> (FakeCore, Session<SignedIn>) {
    let tea = (0..4)
        .map(|at| message_from_other(&format!("t{at}"), &format!("tea {at}")))
        .collect();
    let client: FakeClient = fake_client()
        .with_room(room_summary(ROOM), tea)
        .with_room(
            room_summary(OTHER),
            vec![message_from_other("o", "more tea")],
        );
    let core = fake_core(&client);
    core.set_search_pause(Duration::ZERO);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core.show_room(Some(ROOM));
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.pump();
    block_on(core.open_search(&session).expect("the search opens"));
    (core, session)
}

fn search(core: &FakeCore) -> SearchVm {
    let search = core.search().snapshot();
    search.as_ref().clone().expect("the search is open")
}

#[test]
fn it_searches_the_open_room_then_every_room() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "more").expect("a search"));
    assert!(search(&core).hits.is_empty());

    let wider = core.search_in(&session, SearchScope::Everywhere);
    block_on(wider.expect("a search"));
    let found = search(&core);
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits.first().map(|hit| hit.room.as_str()), Some(OTHER));
}

#[test]
fn a_search_replaced_while_typing_does_not_show() {
    let (core, session) = subject();
    let first = core.type_search(&session, "tea").expect("a search");
    let second = core.type_search(&session, "tea 3").expect("a search");
    block_on(second);
    block_on(first);
    assert_eq!(search(&core).hits.len(), 1);
}

#[test]
fn more_results_are_asked_for_until_there_are_none() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "tea").expect("a search"));
    assert!(search(&core).more);
    block_on(core.more_results(&session).expect("more results"));
    let found = search(&core);
    assert_eq!(found.hits.len(), 4);
    assert!(!found.more);
    assert!(core.more_results(&session).is_none());
}

#[test]
fn signing_out_ends_the_search_and_forgets_what_was_searched_for() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "tea").expect("a search"));
    core.keep_search();
    let _ = block_on(core.sign_out(session));
    assert!(core.search().snapshot().is_none());

    let session = fresh_signed_in(&core);
    if let Some(opening) = core.open_search(&session) {
        block_on(opening);
    }
    let offered = search(&core).suggestions;
    assert!(
        !offered.iter().any(|offer| offer.text.contains("tea")),
        "the last account's search is offered"
    );
}
