//! The room list and the open room's timeline in the iced window, over the real core and its
//! in-memory back-end.

mod support;

use photon_iced::shell::Message;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

#[test]
fn signing_in_lists_the_joined_rooms() {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    for name in ["General", "Random"] {
        assert!(shows(&shell, name), "the room list does not show {name:?}");
    }
}

#[test]
fn opening_a_room_shows_its_messages() {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "hello there"), "the message is not shown");
    assert!(shows(&shell, "Bob"), "the sender is not shown");
}

#[test]
fn the_timeline_asks_for_a_room_before_one_is_open() {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    assert!(
        shows(&shell, "Pick a room."),
        "the empty timeline says nothing"
    );
}
