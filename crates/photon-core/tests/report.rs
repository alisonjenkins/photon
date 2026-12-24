//! Reporting a message of the open room, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::report::ReportApi;
use photon_api::report::ReportState;
use photon_api::report::ReportVm;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::RoomSummary;
use photon_client::SendState;
use photon_client::fake::FakeClient;
use photon_client::fake::FakeReport;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";

/// Signed in with a room open that holds `$spam` from someone else, a deleted `$gone`, and
/// `$mine`.
fn opened(encrypted: bool) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let mut gone = message_from_other("gone", "");
    let mut mine = message_from_other("mine", "hello");
    if let (ItemBody::Event(gone), ItemBody::Event(mine)) = (&mut gone.body, &mut mine.body) {
        gone.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
        mine.send_state = Some(SendState::Sent);
    }
    let room = RoomSummary {
        encrypted,
        ..support::room_summary(ROOM)
    };
    let said = vec![message_from_other("spam", "buy now"), gone, mine];
    let client = fake_client().with_room(room, said);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, session, client)
}

fn card(core: &FakeCore) -> Option<ReportVm> {
    core.reporting().snapshot().as_ref().clone()
}

fn state(core: &FakeCore) -> Option<ReportState> {
    card(core).map(|card| card.state)
}

fn spam() -> EventId {
    EventId::new("$spam")
}

fn reported(reason: Option<&str>) -> FakeReport {
    FakeReport {
        room_id: ROOM.to_owned(),
        event_id: "$spam".to_owned(),
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn the_card_shows_the_message_and_says_when_it_cannot_be_read() {
    for encrypted in [true, false] {
        let (core, ..) = opened(encrypted);
        assert!(core.open_report(&spam()));
        let card = card(&core).expect("the card is open");
        assert_eq!(card.preview.as_ref(), "buy now");
        assert_eq!(card.encrypted, encrypted);
        assert_eq!(card.state, ReportState::NotAsked);
    }
}

#[test]
fn a_report_goes_out_once_with_its_reason() {
    let (core, session, client) = opened(true);
    core.open_report(&spam());
    let sending = core.send_report(&session, "  spam \n").expect("it is sent");
    assert_eq!(state(&core), Some(ReportState::Sending));
    assert!(core.send_report(&session, "spam").is_none(), "sent twice");
    block_on(sending);
    assert_eq!(state(&core), Some(ReportState::Sent));
    assert!(core.send_report(&session, "spam").is_none(), "sent again");
    assert_eq!(client.reports(), [reported(Some("spam"))]);
}

#[test]
fn a_blank_reason_is_none() {
    let (core, session, client) = opened(true);
    core.open_report(&spam());
    block_on(core.send_report(&session, " ").expect("it is sent"));
    assert_eq!(client.reports(), [reported(None)]);
}

#[test]
fn a_report_that_fails_can_be_sent_again() {
    let (core, session, client) = opened(true);
    core.open_report(&spam());
    client.fail_next(Operation::Report, "no network");
    block_on(core.send_report(&session, "").expect("it is sent"));
    assert_eq!(state(&core), Some(ReportState::Failed));
    block_on(core.send_report(&session, "").expect("it is sent again"));
    assert_eq!(state(&core), Some(ReportState::Sent));
    assert_eq!(client.reports().len(), 1);
}

#[test]
fn a_closed_card_stays_closed_when_its_report_arrives() {
    let (core, session, client) = opened(true);
    core.open_report(&spam());
    let sending = core.send_report(&session, "").expect("it is sent");
    core.close_report();
    block_on(sending);
    assert_eq!(card(&core), None);
    assert_eq!(client.reports().len(), 1);
}

#[test]
fn ones_own_a_deleted_and_an_unknown_message_are_not_reported() {
    let (core, ..) = opened(true);
    for event in ["$mine", "$gone", "$nowhere"] {
        assert!(!core.open_report(&EventId::new(event)), "{event}");
        assert_eq!(card(&core), None);
    }
}

#[test]
fn signing_out_closes_the_card() {
    let (core, session, _client) = opened(true);
    core.open_report(&spam());
    drop(block_on(core.sign_out(session)));
    assert_eq!(card(&core), None);
}
