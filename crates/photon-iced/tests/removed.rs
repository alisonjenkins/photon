//! The notice about a room someone removed the user from (B99), in the iced window.
#![allow(clippy::panic, clippy::expect_used)]

mod support;

use photon_client::Removed;
use photon_iced::removed::DISMISS;
use photon_iced::shell::Message;
use support::{click, client, room, send, shell_with_port, shows};

const GAMES: &str = "!games:example.org";

#[test]
fn a_removal_says_who_and_why_until_dismissed_and_the_room_closes() {
    let client = client().with_room(room(GAMES, "Games"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Games");
    assert!(!shows(&shell, "Pick a room."));

    port.deliver_removed(Removed {
        room_id: GAMES.to_owned(),
        room_name: "Games".to_owned(),
        event_id: "$out".to_owned(),
        by: "Ana".to_owned(),
        banned: false,
        reason: Some("too much spam".to_owned()),
    });
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Ana removed you from Games"));
    assert!(shows(&shell, "Reason: too much spam"));
    assert!(shows(&shell, "Pick a room."), "the room is still on screen");
    assert!(!shows(&shell, "Room info"), "its panel can still be opened");

    click(&mut shell, DISMISS);
    assert!(!shows(&shell, "Ana removed you from Games"));
}
