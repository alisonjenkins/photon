//! Seeing a message's source in the iced window, over the real core and its in-memory back-end.

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::source::TITLE;
use photon_iced::timeline::TimelineMsg;
use photon_iced::timeline::VIEW_SOURCE;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

#[test]
fn the_menu_shows_a_messages_source_until_escape() {
    let mut shell: Shell<FakeCore> = shell(client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello")],
    ));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    let row = Arc::from("m1");
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
    click(&mut shell, VIEW_SOURCE);
    assert!(shows(&shell, TITLE), "the card did not open");
    assert!(shows(&shell, "{\n  \"event_id\": \"$m1\"\n}"), "no source");
    assert!(shows(&shell, "Copy"), "it cannot be copied");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE), "the card stayed open");
}
