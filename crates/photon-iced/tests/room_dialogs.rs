//! The create-room and start-chat dialogs (spec 017, T033, rows 18 and 19): cards opened from
//! the room list, whose fields and buttons Tab reaches, that make the room or chat and open it.

mod support;

use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::rooms::{RoomPrivacy, RoomsApi};
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::dialogs::DialogMsg;
use photon_iced::menu::Menu;
use photon_iced::menu::MenuMsg;
use photon_iced::shell::{Message, Shell};
use support::keyboard::{Key, Keyboard};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const FRIEND: &str = "@friend:example.org";

fn signed_in() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

/// What a chat the homeserver refuses says.
const REFUSED: &str = "Starting the direct message failed. The log has details.";

/// Signed in, with the start-chat card refused once.
fn refused_chat() -> Shell<FakeCore> {
    let client = client();
    client.fail_next(Operation::StartDm, "no");
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::add_room(&mut shell, "Start chat");
    dialog(&mut shell, DialogMsg::User(FRIEND.to_owned()));
    click(&mut shell, "Start");
    shell
}

fn dialog(shell: &mut Shell<FakeCore>, message: DialogMsg) {
    send(shell, Message::Dialog(message));
}

#[test]
fn the_room_list_offers_both_dialogs() {
    let mut shell = signed_in();
    click(&mut shell, "Add or find a room");

    assert!(
        shows(&shell, "New room"),
        "no button opens the create-room dialog"
    );
    assert!(
        shows(&shell, "Start chat"),
        "no button opens the start-chat dialog"
    );
}

#[test]
fn creating_a_room_opens_it_and_closes_the_card() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "New room");
    assert!(
        shows(&shell, "Create a room"),
        "the create-room card is not shown"
    );

    dialog(&mut shell, DialogMsg::Name("Planning".to_owned()));
    dialog(&mut shell, DialogMsg::Topic("Next steps".to_owned()));
    click(&mut shell, "Create room");

    assert!(
        !shows(&shell, "Create a room"),
        "the card stays after the room is made"
    );
    assert!(shows(&shell, "Planning"), "the new room is not listed");
    let open = shell.core().rooms().snapshot().open.clone();
    assert!(
        matches!(&open, photon_api::rooms::RoomOpenState::Open { room } if room.as_str() != GENERAL),
        "the new room is not opened: {open:?}"
    );
}

#[test]
fn the_privacy_choice_reaches_the_request() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "New room");

    // Name, topic, Private, then Public.
    let mut keys = Keyboard::new();
    for _ in 0..4 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    for message in keys.press(shell.view(), Key::Space) {
        send(&mut shell, message);
    }
    dialog(&mut shell, DialogMsg::Name("Lobby".to_owned()));

    assert_eq!(
        shell
            .gui()
            .dialogs()
            .create_request()
            .map(|room| room.privacy),
        Some(RoomPrivacy::Public)
    );
}

#[test]
fn a_refused_create_keeps_the_card_and_what_was_typed() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    client.fail_next(
        photon_client::fake::Operation::CreateRoom,
        "secret detail",
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::add_room(&mut shell, "New room");
    dialog(&mut shell, DialogMsg::Name("Planning".to_owned()));

    click(&mut shell, "Create room");

    assert!(
        shows(&shell, "Create a room"),
        "the card closed on a failure"
    );
    assert!(
        shows(&shell, "Creating the room failed. The log has details."),
        "the failure is not shown"
    );
    assert_eq!(
        shell.gui().dialogs().create_request().map(|room| room.name),
        Some("Planning".to_owned()),
        "the typed name is lost"
    );
}

#[test]
fn starting_a_chat_opens_it_and_closes_the_card() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "Start chat");
    assert!(
        shows(&shell, "Start a chat"),
        "the start-chat card is not shown"
    );

    dialog(&mut shell, DialogMsg::User(FRIEND.to_owned()));
    click(&mut shell, "Start");

    assert!(
        !shows(&shell, "Start a chat"),
        "the card stays after the chat starts"
    );
    // A new chat is a direct message, so the rail's People lists it.
    send(&mut shell, Message::ShowRailEntry(RailEntry::People));
    assert!(shows(&shell, FRIEND), "the chat is not listed");
}

#[test]
fn a_refused_chat_says_why() {
    let shell = refused_chat();

    assert!(
        shows(&shell, "Start a chat"),
        "the card closed on a refusal"
    );
    assert!(
        shows(&shell, REFUSED),
        "the refusal is not shown"
    );
}

#[test]
fn cancel_and_escape_close_the_card() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "New room");
    click(&mut shell, "Cancel");
    assert!(
        !shows(&shell, "Create a room"),
        "Cancel leaves the card open"
    );

    support::add_room(&mut shell, "Start chat");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(
        !shows(&shell, "Start a chat"),
        "Escape leaves the card open"
    );
}

#[test]
fn reopening_starts_with_empty_fields_and_no_old_failure() {
    let mut shell = refused_chat();
    click(&mut shell, "Cancel");

    support::add_room(&mut shell, "Start chat");

    assert_eq!(shell.gui().dialogs().user_id(), Some(""));
    assert!(
        !shows(&shell, REFUSED),
        "the last failure is still shown"
    );
}

#[test]
fn tab_walks_the_create_card_and_enter_or_space_presses() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "New room");

    let mut keys = Keyboard::new();
    let mut pressed = Vec::new();
    // Name, topic, the two privacy options, then the two buttons.
    for _ in 0..3 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    pressed.extend(keys.press(shell.view(), Key::Space));
    let _ = keys.press(shell.view(), Key::Tab);
    pressed.extend(keys.press(shell.view(), Key::Space));
    let _ = keys.press(shell.view(), Key::Tab);
    pressed.extend(keys.press(shell.view(), Key::Enter));
    let _ = keys.press(shell.view(), Key::Tab);
    pressed.extend(keys.press(shell.view(), Key::Enter));

    assert_eq!(
        pressed,
        vec![
            Message::Dialog(DialogMsg::Privacy(RoomPrivacy::Private)),
            Message::Dialog(DialogMsg::Privacy(RoomPrivacy::Public)),
            Message::Dialog(DialogMsg::Submit),
            Message::Dialog(DialogMsg::Cancel),
        ],
        "Tab does not reach each control of the card in order"
    );
}

#[test]
fn shift_tab_walks_the_chat_card_backwards() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "Start chat");

    let mut keys = Keyboard::new();
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let cancel = keys.press(shell.view(), Key::Enter);
    let _ = keys.press(shell.view(), Key::ShiftTab);
    let start = keys.press(shell.view(), Key::Space);

    assert_eq!(cancel, vec![Message::Dialog(DialogMsg::Cancel)]);
    assert_eq!(start, vec![Message::Dialog(DialogMsg::Submit)]);
}

#[test]
fn tab_reaches_the_create_buttons_of_the_rail_and_the_room_list() {
    let shell = signed_in();

    let mut keys = Keyboard::new();
    let mut pressed = Vec::new();
    // Other buttons may sit between the two.
    for _ in 0..12 {
        let _ = keys.press(shell.view(), Key::Tab);
        pressed.extend(keys.press(shell.view(), Key::Enter));
    }
    pressed.retain(|message| {
        matches!(message, Message::Dialog(_) | Message::Menu(MenuMsg::Open(Menu::AddRoom)))
    });

    assert_eq!(
        pressed,
        vec![
            Message::Dialog(DialogMsg::OpenCreateSpace),
            Message::Menu(MenuMsg::Open(Menu::AddRoom)),
        ]
    );
}

#[test]
fn reopening_the_create_card_forgets_the_last_refusal() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    client.fail_next(
        photon_client::fake::Operation::CreateRoom,
        "secret detail",
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::add_room(&mut shell, "New room");
    dialog(&mut shell, DialogMsg::Name("Planning".to_owned()));
    click(&mut shell, "Create room");
    click(&mut shell, "Cancel");

    support::add_room(&mut shell, "New room");

    assert!(
        !shows(&shell, "Creating the room failed. The log has details."),
        "the last failure is still shown"
    );
}

#[test]
fn a_friend_is_found_by_name_and_a_click_starts_the_chat() {
    let person = |id: &str, name: &str| photon_client::FoundUser {
        user_id: id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
    };
    let mut shell = shell(client().with_directory(vec![
        person(FRIEND, "Robin"),
        person("@rob:example.org", "Rob"),
        person("@zed:example.org", "Zed"),
    ]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    support::add_room(&mut shell, "Start chat");
    dialog(&mut shell, DialogMsg::User("rob".to_owned()));
    assert!(shows(&shell, "Robin") && shows(&shell, "Rob"));
    assert!(!shows(&shell, "Zed"), "someone who does not match is listed");

    dialog(&mut shell, DialogMsg::Submit);
    assert!(
        shows(&shell, "Pick someone from the list."),
        "Enter guessed whom to write to"
    );

    click(&mut shell, "Robin");
    assert!(!shows(&shell, "Start a chat"), "the card stays");
    send(&mut shell, Message::ShowRailEntry(RailEntry::People));
    assert!(shows(&shell, FRIEND), "no chat with the person picked");

    support::add_room(&mut shell, "Start chat");
    assert!(!shows(&shell, "Robin"), "the last search is still shown");
}

/// Press the plus under the spaces.
fn press_new_space(shell: &mut Shell<FakeCore>) {
    let messages: Vec<Message> = {
        let mut ui = iced_test::simulator(shell.view());
        let pressed = ui.click(iced_test::selector::id(photon_iced::rail::NEW_SPACE));
        assert!(pressed.is_ok(), "the rail has no button for a new space");
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

#[test]
fn creating_a_space_turns_the_rail_to_it_and_closes_the_card() {
    let mut shell = signed_in();
    press_new_space(&mut shell);
    assert!(shows(&shell, "Create a space"));
    assert!(
        !shows(&shell, "Private: invite only, end-to-end encrypted"),
        "a space is not encrypted"
    );
    dialog(&mut shell, DialogMsg::Name("Work".to_owned()));
    click(&mut shell, "Create space");
    send(&mut shell, Message::CoreChanged);

    assert!(!support::says(&shell, "Create a space"), "the card stays open");
    let nav = shell.core().navigation().snapshot();
    assert_eq!(&*nav.title, "Work");
    assert!(matches!(nav.shown, RailEntry::Space(_)));
}

#[test]
fn a_refused_space_says_why_and_keeps_what_was_typed() {
    let mut shell = signed_in();
    press_new_space(&mut shell);
    click(&mut shell, "Create space");
    assert!(shows(&shell, "Create a space"));
    let failure = shell.core().rooms().snapshot().create.failure.clone();
    let failure = failure.map(|failure| failure.to_string());
    assert!(failure.is_some_and(|words| shows(&shell, &words)));
}

#[test]
fn several_people_added_are_chatted_with_together() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "Start chat");
    for person in [FRIEND, "@pal:example.org"] {
        dialog(&mut shell, DialogMsg::User(person.to_owned()));
        click(&mut shell, photon_iced::people::ADD);
        assert!(shows(&shell, &format!("{person} ×")), "{person} is not added");
    }
    assert_eq!(shell.gui().dialogs().user_id(), Some(""));
    click(&mut shell, "Start");
    assert!(!shows(&shell, "Start a chat"), "the card stays open");
    let rooms = shell.core().room_list().snapshot();
    let names: Vec<&str> = rooms.iter().map(|row| row.name.as_ref()).collect();
    assert!(
        names.contains(&"@friend:example.org, @pal:example.org"),
        "{names:?}"
    );
}
