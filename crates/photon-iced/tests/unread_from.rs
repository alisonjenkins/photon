//! Marking the open room unread from a message's menu in the iced window.

mod support;

use iced::keyboard::Modifiers;
use photon_api::keymap::Key;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::NOT_MARKED_UNREAD;
use photon_iced::shell::Shell;
use photon_iced::shortcuts::Pressed;
use photon_iced::timeline::UNREAD_FROM;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open with one message, whose menu is open too.
fn with_menu() -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("said", "hello there")],
    );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "⋯");
    click(&mut shell, "⋯");
    (shell, client)
}

#[test]
fn the_menu_marks_the_room_unread_from_its_message() {
    let (mut shell, client) = with_menu();
    assert!(!shows(&shell, "New messages"));
    click(&mut shell, UNREAD_FROM);
    assert!(shows(&shell, "New messages"), "no line above the message");
    assert!(!shows(&shell, UNREAD_FROM), "the menu stayed open");
    assert_eq!(client.unread_from(GENERAL).as_deref(), Some("$said"));
}

#[test]
fn a_key_marks_the_open_room_read_again() {
    let (mut shell, client) = with_menu();
    click(&mut shell, UNREAD_FROM);
    let read = client.receipts_sent(GENERAL);
    let keys = Message::Pressed(Pressed {
        key: Key::L,
        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
    });
    send(&mut shell, keys);
    assert_eq!(client.receipts_sent(GENERAL), read.saturating_add(1));
}

#[test]
fn a_mark_the_homeserver_refuses_says_so() {
    let (mut shell, client) = with_menu();
    client.fail_next(Operation::MarkUnread, "no");
    click(&mut shell, UNREAD_FROM);
    assert!(shows(&shell, NOT_MARKED_UNREAD));
    assert!(!shows(&shell, "New messages"));
}
