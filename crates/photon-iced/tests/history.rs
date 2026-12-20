//! The open room's history and read state: older messages load from the top, the "New
//! messages" line sits above the first message not yet read, and the room is marked read
//! while the window has focus.

mod support;

use photon_iced::shell::Message;
use photon_iced::timeline::{LOAD_OLDER, NEW_MESSAGES};
use support::{click, client, message_from_bob, room, send, settle_shows, shell, shows};

const GENERAL: &str = "!general:example.org";

#[test]
fn older_messages_load_from_the_button_above_the_rows() {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("m2", "latest")],
        )
        .with_history(GENERAL, vec![message_from_bob("m1", "long ago")]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "long ago"),
        "older history showed before it was asked for"
    );

    click(&mut shell, LOAD_OLDER);
    settle_shows(&mut shell, "long ago");
    assert!(shows(&shell, "latest"), "the newer message went away");
}

#[test]
fn the_new_messages_line_sits_above_the_first_unread_message() {
    let mut general = room(GENERAL, "General");
    general.unread.messages = 1;
    let client = client().with_room(
        general,
        vec![
            message_from_bob("m1", "read before"),
            message_from_bob("m2", "not yet read"),
        ],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, NEW_MESSAGES), "no New messages line");
}

#[test]
fn a_room_with_nothing_unread_has_no_new_messages_line() {
    let client = client().with_room(room(GENERAL, "General"), vec![message_from_bob("m1", "hi")]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "hi"));
    assert!(!shows(&shell, NEW_MESSAGES), "a line with nothing new");
}

#[test]
fn the_open_room_is_marked_read_only_while_the_window_has_focus() {
    let mut general = room(GENERAL, "General");
    general.unread.messages = 1;
    let fake = client().with_room(general, vec![message_from_bob("m1", "hello")]);
    let mut shell = shell(fake.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::WindowFocused(false));
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "hello"));
    assert_eq!(
        fake.receipts_sent(GENERAL),
        0,
        "marked read in the background"
    );

    send(&mut shell, Message::WindowFocused(true));
    assert_eq!(
        fake.receipts_sent(GENERAL),
        1,
        "not marked read on coming back"
    );
}
