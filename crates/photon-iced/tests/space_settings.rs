//! A space's settings in the iced window (spec 021 R12), over the real core and its in-memory
//! back-end.

mod support;

use photon_api::RoomId;
use photon_api::leave::LeaveApi;
use photon_api::navigation::RailEntry;
use photon_api::room_info::RoomInfoApi;
use photon_api::space_rooms::{SpaceChange, SpaceRoomsApi};
use photon_client::RoomKind;
use photon_client::RoomPowers;
use photon_client::SpaceChild;
use photon_client::SpaceChildren;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::room_list::SPACE_SETTINGS;
use photon_iced::shell::{Message, Shell};
use photon_iced::space_rooms::SpaceRoomsMsg;
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const WORK: &str = "!work:example.org";
const GARDEN: &str = "!garden:example.org";
const ELSEWHERE: &str = "!elsewhere:example.org";
const BOB: &str = "@bob:example.org";

/// The room list shows the rooms of Work, which this account runs.
fn in_work() -> (Shell<FakeCore>, FakeClient) {
    let mut work = room(WORK, "Work");
    work.kind = RoomKind::Space {
        children: vec![GENERAL.to_owned()],
    };
    work.powers = RoomPowers {
        edit_room: true,
        ..RoomPowers::default()
    };
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GARDEN, "Garden"), Vec::new())
        .with_room(work, Vec::new());
    let child = |id: &str, name: &str| SpaceChild {
        room_id: id.to_owned(),
        name: Some(name.to_owned()),
        avatar: None,
        order: None,
        joined: true,
    };
    client.set_space_children(
        WORK,
        SpaceChildren {
            children: vec![child(GENERAL, "General"), child(ELSEWHERE, "Elsewhere")],
            may_change: true,
        },
    );
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let entry = RailEntry::Space(RoomId::new(WORK));
    send(&mut shell, Message::ShowRailEntry(entry));
    (shell, server)
}

fn press_settings(shell: &mut Shell<FakeCore>) {
    let messages: Vec<Message> = {
        let mut ui = iced_test::simulator(shell.view());
        let pressed = ui.click(iced_test::selector::id(SPACE_SETTINGS));
        assert!(pressed.is_ok(), "no button opens the space's settings");
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

fn panel(shell: &Shell<FakeCore>) -> Option<RoomId> {
    let panel = shell.core().room_info().snapshot();
    panel.as_ref().as_ref().map(|panel| panel.room.clone())
}

#[test]
fn only_a_space_has_settings_beside_its_name() {
    let (mut shell, _) = in_work();
    let has = |shell: &Shell<FakeCore>| {
        let mut ui = iced_test::simulator(shell.view());
        ui.find(iced_test::selector::id(SPACE_SETTINGS)).is_ok()
    };
    assert!(has(&shell));
    send(&mut shell, Message::ShowRailEntry(RailEntry::Home));
    assert!(!has(&shell));
}

#[test]
fn the_settings_open_with_no_room_open_and_say_nothing_of_messages() {
    let (mut shell, _) = in_work();
    press_settings(&mut shell);
    assert_eq!(panel(&shell), Some(RoomId::new(WORK)));
    for words in [
        "Space settings",
        "Edit",
        "Leave space",
        "Invite",
        "Who can join: Only people who are invited",
    ] {
        assert!(shows(&shell, words), "the card does not show {words:?}");
    }
    for words in [
        "Room info",
        "Notifications",
        "Messages are not encrypted.",
        "Who can read messages: Members, from the start",
    ] {
        assert!(!shows(&shell, words), "the card shows {words:?}");
    }
    click(&mut shell, "What each role may do");
    assert!(shows(&shell, "Invite people: Everyone"));
    assert!(!shows(&shell, "Send messages: Everyone"));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert_eq!(panel(&shell), None);
}

#[test]
fn someone_is_invited_to_the_space() {
    let (mut shell, server) = in_work();
    press_settings(&mut shell);
    click(&mut shell, "Invite");
    let bob = RoomInfoMsg::PickPerson(photon_api::UserId::new(BOB));
    send(&mut shell, Message::RoomInfo(bob));
    assert_eq!(server.invited(), [(WORK.to_owned(), BOB.to_owned())]);
}

#[test]
fn leaving_asks_first_over_the_settings() {
    let (mut shell, _) = in_work();
    press_settings(&mut shell);
    click(&mut shell, "Leave space");
    let leaving = shell.core().leaving().snapshot();
    assert!(leaving.as_ref().is_some());
    assert!(shows(&shell, "Leave Work?"));
}

#[test]
fn opening_a_room_puts_the_settings_away() {
    let (mut shell, _) = in_work();
    press_settings(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    assert_eq!(panel(&shell), None);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    assert_eq!(panel(&shell), Some(RoomId::new(GENERAL)));
    assert!(shows(&shell, "Leave room"));
}

fn rooms(shell: &Shell<FakeCore>) -> Vec<String> {
    let list = shell.core().space_rooms().snapshot();
    let list = list.as_ref().as_ref();
    list.into_iter()
        .flat_map(|list| list.rooms.iter())
        .map(|room| room.name.to_string())
        .collect()
}

#[test]
fn a_room_is_found_added_moved_and_removed() {
    let (mut shell, _) = in_work();
    press_settings(&mut shell);
    assert_eq!(rooms(&shell), ["General", "Elsewhere"]);
    assert!(shows(&shell, "Elsewhere"));

    click(&mut shell, "Add a room");
    assert!(shows(&shell, "Garden"));
    let query = |words: &str| Message::SpaceRooms(SpaceRoomsMsg::Query(words.to_owned()));
    send(&mut shell, query("zzz"));
    assert!(shows(&shell, "No other room you are in matches."));
    send(&mut shell, query("gar"));
    // The card is longer than this window, so the button may be out of view.
    let add = SpaceChange::Add(RoomId::new(GARDEN));
    send(&mut shell, Message::SpaceRooms(SpaceRoomsMsg::Change(add)));
    assert_eq!(rooms(&shell), ["General", "Elsewhere", "Garden"]);
    assert!(shows(&shell, "No other room you are in matches."));

    let up = SpaceChange::Up(RoomId::new(GARDEN));
    send(&mut shell, Message::SpaceRooms(SpaceRoomsMsg::Change(up)));
    assert_eq!(rooms(&shell), ["General", "Garden", "Elsewhere"]);

    // The first Remove is General's.
    click(&mut shell, "Remove");
    assert_eq!(rooms(&shell), ["Garden", "Elsewhere"]);
}

#[test]
fn closing_the_settings_closes_the_rooms_too() {
    let (mut shell, _) = in_work();
    press_settings(&mut shell);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shell.core().space_rooms().snapshot().is_none());
}
