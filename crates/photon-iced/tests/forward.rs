//! Forwarding a message in the iced window, over the real core and its in-memory back-end.

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::forward::ForwardMsg;
use photon_iced::forward::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::FORWARD;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// General open, with the forward card up for its one message.
fn with_card() -> Shell<FakeCore> {
    let mut shell = shell(
        client()
            .with_room(
                room(GENERAL, "General"),
                vec![message_from_bob("m1", "worth passing on")],
            )
            .with_room(room(RANDOM, "Random"), Vec::new()),
    );
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    let row = Arc::from("m1");
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
    click(&mut shell, FORWARD);
    shell
}

#[test]
fn a_message_is_forwarded_to_the_room_the_search_finds() {
    let mut shell = with_card();
    assert!(shows(&shell, TITLE), "the card did not open");
    send(
        &mut shell,
        Message::Forward(ForwardMsg::Query("rand".to_owned())),
    );

    click(&mut shell, "Send");
    assert!(shows(&shell, "Sent"), "the card does not say it went");

    click(&mut shell, "Done");
    assert!(!shows(&shell, TITLE), "the card stayed open");
    send(&mut shell, Message::OpenRoom(RoomId::new(RANDOM)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "worth passing on"), "it is not in the room");
}

#[test]
fn escape_closes_the_card() {
    let mut shell = with_card();
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
}
