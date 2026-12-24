//! The friends list in the iced window (backlog B109), over the real core and its in-memory
//! back-end: someone added from their profile stands in the list, which opens the chat with them.

mod support;

use photon_client::SeenPresence;
use photon_iced::friends::{ADD, REMOVE, TITLE};
use photon_iced::shell::Message;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

#[test]
fn a_friend_added_from_their_profile_is_listed_and_chatted_with() {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    client.set_seen_presence("@bob:example.org", SeenPresence::Online);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Bob");
    click(&mut shell, ADD);
    assert!(shows(&shell, REMOVE));
    click(&mut shell, "Close profile");

    click(&mut shell, TITLE);
    for words in ["Online — 1", "@bob:example.org", "● Online"] {
        assert!(shows(&shell, words), "the list does not show {words:?}");
    }

    // Their profile opens over the list, which is there again once it closes.
    click(&mut shell, "@bob:example.org");
    assert!(shows(&shell, "Close profile"));
    click(&mut shell, "Close profile");
    assert!(shows(&shell, "Online — 1"));

    click(&mut shell, "Chat");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Online — 1"), "the list stays over the chat");
}

#[test]
fn the_list_says_so_while_there_is_nobody() {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, TITLE);
    assert!(shows(&shell, "Close"));
    click(&mut shell, "Close");
    assert!(!shows(&shell, "Close"));
}
