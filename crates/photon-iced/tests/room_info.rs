//! The room panel in the iced window (spec 021 T040), over the real core and its in-memory
//! back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_client::RoomKind;
use photon_client::RoomMember;
use photon_client::RoomSummary;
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
    assert!(!shows(&shell, "1 person"), "the panel stayed open");
}

#[test]
fn a_new_topic_shows_while_the_panel_is_open() {
    let (mut shell, server) = in_general();
    click(&mut shell, "Room info");
    server.set_topic(GENERAL, "Dinner");
    // The fake back-end ends a wait at once, so the test starts the next one.
    send(&mut shell, Message::RoomInfo(RoomInfoMsg::Read(true)));
    // The line over the chat has it too, once the room list hears of it.
    assert!(shows(&shell, "Dinner"));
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

#[test]
fn the_panel_names_the_rooms_space_and_leads_to_it() {
    let work = RoomSummary {
        kind: RoomKind::Space {
            children: vec![GENERAL.to_owned(), RANDOM.to_owned()],
        },
        ..room("!work:example.org", "Work")
    };
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(RANDOM, "Random"), Vec::new())
        .with_room(room("!lone:example.org", "Lone"), Vec::new())
        .with_room(work, Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Lone");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    assert!(!shows(&shell, "Space"), "a room in no space names one");

    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Space"), "the room's space is not named");
    assert!(!shows(&shell, "Random"), "Home lists a room of the space");
    click(&mut shell, "Work");
    assert!(shows(&shell, "Random"), "the list does not show the space");
}
