//! The room panel in the iced window (spec 021 T040), over the real core and its in-memory
//! back-end.
#![allow(clippy::panic)]

mod support;

use photon_client::RoomMember;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::shell::{Message, Shell};
use support::{USER, click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

fn in_general() -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(RANDOM, "Random"), Vec::new())
        .with_members(
            GENERAL,
            vec![RoomMember {
                user_id: USER.to_owned(),
                display_name: Some("Alice".to_owned()),
                avatar: None,
                power_level: 100,
            }],
        );
    client.set_topic(GENERAL, "Plans and lunch");
    client.set_topic(RANDOM, "Anything else");
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, server)
}

#[test]
fn the_button_opens_the_panel_and_closes_it() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Room info");
    for words in ["Plans and lunch", "1 person", "Messages are not encrypted."] {
        assert!(shows(&shell, words), "the panel does not show {words:?}");
    }
    click(&mut shell, "Close room info");
    assert!(!shows(&shell, "Plans and lunch"), "the panel stayed open");
}

#[test]
fn a_new_topic_shows_while_the_panel_is_open() {
    let (mut shell, server) = in_general();
    click(&mut shell, "Room info");
    server.set_topic(GENERAL, "Dinner");
    // The fake back-end ends a wait at once, so the test starts the next one.
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::Read(true)));
    assert!(shows(&shell, "Dinner") && !shows(&shell, "Plans and lunch"));
}

#[test]
fn the_people_line_swaps_the_panel_for_the_member_list_and_back() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Room info");
    click(&mut shell, "1 person");
    assert!(shows(&shell, "Close members") && !shows(&shell, "Close room info"));
    // Room info is still above the timeline.
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::Toggle));
    assert!(shows(&shell, "Close room info") && !shows(&shell, "Close members"));
}

#[test]
fn escape_closes_the_panel_and_another_room_moves_it() {
    let (mut shell, _) = in_general();
    click(&mut shell, "Room info");
    send(
        &mut shell,
        Message::OpenRoom(photon_api::RoomId::new(RANDOM)),
    );
    assert!(
        shows(&shell, "Anything else"),
        "the panel kept the old room"
    );

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Close room info"), "the panel stayed open");
}
