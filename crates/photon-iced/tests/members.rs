//! A room's member list in the iced window (spec 018 US2), over the real core and its
//! in-memory back-end: the Members button lists the room's members, and a name opens their
//! profile card.
#![allow(clippy::panic)]

mod support;

use elementium_client::RoomMember;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::Message;
use support::{USER, click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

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
    watcher.set_seen_presence("@bob:example.org", elementium_client::SeenPresence::Busy);
    let server = watcher.clone();
    let mut shell = shell(watcher);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Members");
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "● Do not disturb"),
        "the list has no presence"
    );

    server.set_seen_presence("@bob:example.org", elementium_client::SeenPresence::Online);
    send(&mut shell, Message::MembersPresenceRefreshed);
    assert!(
        shows(&shell, "● Online"),
        "a refresh did not fetch it again"
    );

    click(&mut shell, "Bob");
    assert!(
        shows(&shell, "Close profile"),
        "the name no longer opens the card"
    );
}
