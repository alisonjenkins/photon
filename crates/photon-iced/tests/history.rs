//! The open room's history and read state: older messages load by themselves, the "New
//! messages" line sits above the first message not yet read, and the room is marked read
//! while the window has focus.

mod support;

use photon_iced::shell::Message;
use photon_iced::timeline::{LOADING_OLDER, NEW_MESSAGES};
use support::{click, client, draw, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

#[test]
fn older_messages_load_by_themselves_until_the_start_of_the_room() {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("m2", "latest")],
        )
        .with_history(
            GENERAL,
            (0..5)
                .map(|at| message_from_bob(&format!("o{at}"), &format!("long ago {at}")))
                .collect(),
        );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "long ago 4"),
        "older history showed before it was asked for"
    );

    // The fake's pages hold two messages, so the first does not reach the oldest.
    for _ in 0..3 {
        draw(&mut shell);
    }
    assert!(shows(&shell, "long ago 0"), "the oldest message did not load");
    assert!(!shows(&shell, LOADING_OLDER), "still loading at the start");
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

#[test]
fn a_room_behind_the_room_list_of_a_phone_stays_unread() {
    use photon_iced::panels::PanelMsg;

    let mut general = room(GENERAL, "General");
    general.unread.messages = 1;
    let fake = client().with_room(general, vec![message_from_bob("m1", "hello")]);
    let mut shell = shell(fake.clone());
    support::sign_in(&mut shell);
    let phone = iced::Size::new(390.0, 780.0);
    send(&mut shell, Message::Panels(PanelMsg::Resized(phone)));
    send(&mut shell, Message::WindowFocused(false));
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Open rooms");
    send(&mut shell, Message::WindowFocused(true));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(fake.receipts_sent(GENERAL), 0, "nobody saw the message");

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "hello"));
    assert_eq!(fake.receipts_sent(GENERAL), 1);
}
