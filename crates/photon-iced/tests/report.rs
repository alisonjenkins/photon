//! Reporting a message in the iced window, over the real core and its in-memory back-end.

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::report::ReportMsg;
use photon_iced::report::SEND;
use photon_iced::report::SENT;
use photon_iced::report::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::REPORT;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with the report card up for its one message.
fn with_card() -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "buy now")],
    );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    let row = Arc::from("m1");
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
    click(&mut shell, REPORT);
    (shell, client)
}

#[test]
fn a_message_is_reported_with_what_was_typed() {
    let (mut shell, client) = with_card();
    assert!(shows(&shell, TITLE), "the card did not open");
    let reason = ReportMsg::Reason("spam".to_owned());
    send(&mut shell, Message::Report(reason));
    click(&mut shell, SEND);
    assert!(shows(&shell, SENT), "the card does not say it went");
    let reasons: Vec<_> = client.reports().into_iter().map(|sent| sent.reason).collect();
    assert_eq!(reasons, [Some("spam".to_owned())]);

    click(&mut shell, "Done");
    assert!(!shows(&shell, TITLE), "the card stayed open");
}

#[test]
fn escape_closes_the_card_and_sends_nothing() {
    let (mut shell, client) = with_card();
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
    assert_eq!(client.reports(), []);
}
