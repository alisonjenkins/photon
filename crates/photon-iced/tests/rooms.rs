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

#[test]
fn tab_reaches_each_room_and_enter_opens_it() {
    use photon_api::RoomId;
    use support::keyboard::{Key, Keyboard};

    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    let mut keys = Keyboard::new();
    // The rail's People, Home, Mentions, new space and own picture, the list's filter and "+",
    // Calls, Friends and Saved messages come first.
    for _ in 0..10 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    let mut opened = Vec::new();
    for _ in 0..2 {
        let _ = keys.press(shell.view(), Key::Tab);
        opened.extend(keys.press(shell.view(), Key::Enter));
    }
    opened.sort_by_key(|message| format!("{message:?}"));

    assert_eq!(
        opened,
        vec![
            Message::OpenRoom(RoomId::new(GENERAL)),
            Message::OpenRoom(RoomId::new("!random:example.org")),
        ],
        "Tab then Enter does not open each room in turn"
    );
}

#[test]
fn a_loaded_list_and_a_quiet_room_show_no_placeholder_lines() {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    assert!(
        !shows(&shell, "Loading rooms…"),
        "the loaded room list still says it is loading"
    );
    // With nobody typing, the typing line would read " typing…" (an empty list of names).
    assert!(
        !shows(&shell, " typing…"),
        "the timeline says someone is typing when nobody is"
    );
}

#[test]
fn the_rail_shows_direct_messages_under_people_and_rooms_under_home() {
    let mut ana = room("!ana:example.org", "Ana");
    ana.kind = photon_client::RoomKind::Direct;
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(ana, Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "Home"), "the list is not headed Home");
    assert!(shows(&shell, "General"), "Home does not list the room");
    assert!(!shows(&shell, "Ana"), "Home lists a direct message");

    click(&mut shell, "@");

    assert!(shows(&shell, "People"), "the list is not headed People");
    assert!(
        shows(&shell, "Ana"),
        "People does not list the direct message"
    );
    assert!(!shows(&shell, "General"), "People lists a room");
}
