//! Leaving a room in the iced window (spec 021 T041), over the real core and its in-memory
//! back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_client::RoomMember;
use photon_client::fake::Operation;
use photon_core::{FakeCallCommand, FakeCore};
use photon_iced::cards::CardsMsg;
use photon_iced::leave::LeaveMsg;
use photon_iced::shell::{Message, Shell};
use support::{USER, click, client, room, send, settle_shows, shell, shows};

const GENERAL: &str = "!general:example.org";
const GAMES: &str = "!games:example.org";
const LAST_ADMIN: &str = "You are the only admin. If you leave, nobody can manage this room.";

fn member(user_id: &str, name: &str, power_level: i64) -> RoomMember {
    RoomMember {
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
        power_level,
    }
}

/// General is open with its room panel, and Games is the other room.
fn in_general() -> (Shell<FakeCore>, photon_client::fake::FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GAMES, "Games"), Vec::new())
        .with_members(
            GENERAL,
            vec![
                member(USER, "Alice", 100),
                member("@bob:example.org", "Bob", 0),
            ],
        );
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    (shell, server)
}

#[test]
fn the_only_admin_is_warned_and_leaving_clears_the_room_away() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Leave room");
    assert!(shows(&shell, "Leave General?"), "the card did not open");
    assert!(shows(&shell, LAST_ADMIN), "the only admin is not warned");

    click(&mut shell, "Leave");
    assert!(!shows(&shell, "Leave General?"), "the card stayed open");
    assert!(!shows(&shell, "Close room info"), "the room panel stayed");
    assert!(!shows(&shell, "General"), "the room is still shown");
    assert!(shows(&shell, "Pick a room."), "a room is still open");
    assert!(shows(&shell, "Games"), "another room went too");
    assert!(shell.gui().open_room_id().is_none());

    click(&mut shell, "Games");
    assert!(shows(&shell, "Members"), "another room does not open after");
}

#[test]
fn the_member_list_has_no_leave_button() {
    let (mut shell, _) = in_general();
    assert!(shows(&shell, "Leave room"), "the panel cannot leave");
    click(&mut shell, "Members");
    assert!(shows(&shell, "Close members"), "the list did not open");
    assert!(!shows(&shell, "Leave room"), "the list still can leave");
}

#[test]
fn staying_or_escape_keeps_the_room() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Leave room");
    click(&mut shell, "Stay");
    assert!(!shows(&shell, "Leave General?"), "Stay left the card open");
    click(&mut shell, "Leave room");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(
        !shows(&shell, "Leave General?"),
        "Escape left the card open"
    );
    assert!(shows(&shell, "Close room info"), "Escape closed two cards");
    // With the room panel gone too, nothing covers the rooms.
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shows(&shell, "General"), "the room was left");
}

#[test]
fn a_refused_leave_says_why_and_keeps_the_room() {
    let (mut shell, server) = in_general();
    server.fail_next(Operation::LeaveRoom, "the server is down");
    click(&mut shell, "Leave room");
    click(&mut shell, "Leave");
    assert!(
        shows(&shell, "Leaving the room failed. The log has details."),
        "the card does not say why"
    );
    assert!(shows(&shell, "Leave"), "the user cannot try again");

    click(&mut shell, "Leave");
    assert!(
        shows(&shell, "Pick a room."),
        "the second try did not leave"
    );
}

#[test]
fn leaving_the_room_of_a_call_leaves_the_call_first() {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GAMES, "Games"), Vec::new());
    let (mut shell, port) = support::shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "In the call.");
    port.take_requests();

    send(
        &mut shell,
        Message::Leave(LeaveMsg::Ask(RoomId::new(GENERAL))),
    );
    assert!(
        shows(
            &shell,
            "You are in this room's call, which you will leave too."
        ),
        "the card does not say the call ends"
    );
    // Sent, not clicked: the call bar behind the card has a Leave of its own.
    send(&mut shell, Message::Leave(LeaveMsg::Confirm));
    settle_shows(&mut shell, "Pick a room.");
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::Leave));
    assert_eq!(port.take_requests(), ["leave_room"]);
}

#[test]
fn the_only_admin_makes_someone_an_admin_from_the_card() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Leave room");
    click(&mut shell, "Bob");
    assert!(!shows(&shell, "Bob is an admin now."), "it did not ask");
    click(&mut shell, "Make admin");
    assert!(shows(&shell, "Bob is an admin now."));
    assert!(!shows(&shell, LAST_ADMIN), "the warning stayed");
    click(&mut shell, "Leave");
    assert!(!shows(&shell, "Leave General?"), "the card stayed open");
}
