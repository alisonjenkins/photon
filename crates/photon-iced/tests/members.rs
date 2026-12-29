//! A room's member list in the iced window (spec 018 US2), over the real core and its
//! in-memory back-end: the Members button lists the room's members, and a name opens their
//! profile card.
#![allow(clippy::panic)]

mod support;

use photon_client::RoomMember;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::Message;
use iced::Size;
use photon_iced::panels::PanelMsg;
use support::{USER, click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

fn member(user_id: &str, name: &str, power_level: i64) -> RoomMember {
    RoomMember {
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
        power_level,
    }
}

fn in_general() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_members(
            GENERAL,
            vec![
                member(USER, "Alice", 100),
                member("@bob:example.org", "Bob", 0),
            ],
        );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn the_members_button_lists_the_room_by_role() {
    let mut shell = in_general();
    click(&mut shell, "Members");
    for words in [
        "Members — 2",
        "Admins — 1",
        "Alice (you)",
        "Members — 1",
        "Bob",
    ] {
        assert!(shows(&shell, words), "the list does not show {words:?}");
    }
}

#[test]
fn a_members_name_opens_their_card_and_closing_returns_to_the_list() {
    let mut shell = in_general();
    click(&mut shell, "Members");
    click(&mut shell, "Bob");
    assert!(shows(&shell, "Close profile"), "the card did not open");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shows(&shell, "Close members"), "the list did not come back");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Close members"), "the list stayed open");
}

#[test]
fn the_list_shows_presence_beside_names_and_a_refresh_keeps_it_fresh() {
    let watcher = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_members(
            GENERAL,
            vec![
                member(USER, "Alice", 100),
                member("@bob:example.org", "Bob", 0),
            ],
        );
    watcher.set_seen_presence("@bob:example.org", photon_client::SeenPresence::Busy);
    let server = watcher.clone();
    let mut shell = shell(watcher);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Members");
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "Bob ● Do not disturb"),
        "the list has no presence"
    );

    server.set_seen_presence("@bob:example.org", photon_client::SeenPresence::Online);
    send(&mut shell, Message::MembersPresenceRefreshed);
    assert!(
        shows(&shell, "Bob ● Online"),
        "a refresh did not fetch it again"
    );

    click(&mut shell, "Bob");
    assert!(
        shows(&shell, "Close profile"),
        "the name no longer opens the card"
    );
}

/// Signed in with General open; Random has only Cleo.
fn in_two_rooms() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("m1", "lunch")],
        )
        .with_room(room(RANDOM, "Random"), Vec::new())
        .with_members(GENERAL, vec![member("@bob:example.org", "Bob", 0)])
        .with_members(RANDOM, vec![member("@cleo:example.org", "Cleo", 0)]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn resize(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, width: f32) {
    let size = Size::new(width, 768.0);
    send(shell, Message::Panels(PanelMsg::Resized(size)));
}

#[test]
fn the_room_stays_usable_beside_the_list_and_the_button_closes_it() {
    let mut shell = in_two_rooms();
    resize(&mut shell, 1280.0);
    click(&mut shell, "Members");
    assert!(shows(&shell, "Members — 1") && shows(&shell, "lunch"));
    assert!(!shell.gui().has_card(), "the list is a card over the window");
    click(&mut shell, "Members");
    assert!(!shows(&shell, "Members — 1"), "the button did not close it");
}

#[test]
fn picking_another_room_moves_the_list_to_it() {
    let mut shell = in_two_rooms();
    resize(&mut shell, 1280.0);
    click(&mut shell, "Members");
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Cleo"), "the list does not show the new room");
    assert!(!shows(&shell, "Bob"), "the list still shows the old room");
}

#[test]
fn in_a_narrow_window_the_list_covers_the_chat_until_it_is_closed() {
    let mut shell = in_two_rooms();
    resize(&mut shell, 600.0);
    click(&mut shell, "More");
    click(&mut shell, "Members");
    assert!(shows(&shell, "Members — 1"));
    assert!(
        !shows(&shell, "Members"),
        "the covered chat can still be reached"
    );
    click(&mut shell, "Close members");
    assert!(shows(&shell, "lunch"), "the chat did not come back");
}
