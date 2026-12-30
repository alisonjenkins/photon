//! The menu of a room in the list, in the iced window (parity row R5), over the real core and
//! its in-memory back-end.
#![allow(clippy::panic, clippy::expect_used)]

mod support;

use iced::Event;
use iced::mouse;
use iced_test::simulator;
use photon_api::RoomId;
use photon_api::links::PermalinkFailed;
use photon_api::navigation::RoomFilter;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::room_filter::FilterMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::room_menu;
use photon_iced::room_menu::RoomMenuMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::keyboard::Key;
use support::keyboard::Keyboard;
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const GAMES: &str = "!games:example.org";

fn listed() -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GAMES, "Games"), Vec::new());
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, server)
}

/// Press the right mouse button on the row `label`.
fn right_click(shell: &mut Shell<FakeCore>, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        let at = ui
            .find(label)
            .unwrap_or_else(|error| panic!("no row {label:?}: {error:?}"))
            .bounds()
            .center();
        ui.point_at(at);
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        let _ = ui.simulate([press]);
        ui.into_messages().collect()
    };
    assert!(
        !messages.is_empty(),
        "a right click on {label:?} did nothing"
    );
    for message in messages {
        send(shell, message);
    }
}

fn order(shell: &mut Shell<FakeCore>) -> Vec<String> {
    let rows = shell.gui().room_list_area().rows();
    rows.iter().map(|row| row.name.to_string()).collect()
}

#[test]
fn a_right_click_opens_the_menu_and_a_favourite_moves_to_the_top() {
    let (mut shell, _) = listed();
    assert_eq!(order(&mut shell), ["General", "Games"]);
    right_click(&mut shell, "Games");
    for line in [
        room_menu::MARK_UNREAD,
        room_menu::FAVOURITE,
        room_menu::LOW_PRIORITY,
        room_menu::MUTE,
        room_menu::LEAVE,
    ] {
        assert!(shows(&shell, line), "the menu lacks {line:?}");
    }
    click(&mut shell, room_menu::FAVOURITE);
    assert!(!shows(&shell, room_menu::FAVOURITE), "the menu stayed open");
    assert_eq!(order(&mut shell), ["Games", "General"]);

    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::NOT_FAVOURITE));
    click(&mut shell, room_menu::LOW_PRIORITY);
    assert_eq!(order(&mut shell), ["General", "Games"]);
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::FAVOURITE));
    click(&mut shell, room_menu::NOT_LOW_PRIORITY);
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::LOW_PRIORITY));
}

#[test]
fn a_room_marked_unread_offers_to_be_marked_read() {
    let (mut shell, server) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::MARK_UNREAD);
    right_click(&mut shell, "Games");
    assert!(!shows(&shell, room_menu::MARK_UNREAD));
    click(&mut shell, room_menu::MARK_READ);
    assert_eq!(server.receipts_sent(GAMES), 1);
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::MARK_UNREAD));
}

#[test]
fn a_muted_room_offers_to_be_unmuted() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::MUTE);
    assert!(!shows(&shell, room_menu::MUTE), "the menu stayed open");

    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::UNMUTE);
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::MUTE));
}

#[test]
fn a_room_muted_for_a_while_offers_to_end_it_early() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::SNOOZE_EIGHT_HOURS));
    click(&mut shell, room_menu::SNOOZE_HOUR);
    assert!(!shows(&shell, room_menu::MUTE), "the menu stayed open");

    right_click(&mut shell, "Games");
    assert!(!shows(&shell, room_menu::SNOOZE_HOUR));
    let menu = shell.gui().room_list_area().menu().cloned();
    let until = menu.and_then(|menu| menu.snoozed).expect("it is snoozed");
    click(&mut shell, &room_menu::unsnooze(&until));
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::SNOOZE_HOUR));
}

#[test]
fn someone_is_invited_from_the_menu_of_a_room_that_is_not_open() {
    let bob = photon_client::FoundUser {
        user_id: "@bob:example.org".to_owned(),
        display_name: Some("Bob".to_owned()),
        avatar: None,
    };
    let client = client()
        .with_directory(vec![bob])
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GAMES, "Games"), Vec::new());
    let server = client.clone();
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    // Twice: a search that is open is not closed by asking for it again.
    for _ in 0..2 {
        right_click(&mut shell, "Games");
        click(&mut shell, room_menu::INVITE);
        send(&mut shell, Message::CoreChanged);
        assert!(!shows(&shell, room_menu::FAVOURITE), "the menu stayed open");
        assert!(shows(&shell, "Done inviting"), "no search to invite with");
    }
    let typed = RoomInfoMsg::Person("bo".to_owned());
    send(&mut shell, Message::RoomInfo(typed));
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Bob");
    let invited = [(GAMES.to_owned(), "@bob:example.org".to_owned())];
    assert_eq!(server.invited(), invited);
}

#[test]
fn a_room_one_may_not_invite_to_has_no_such_line() {
    let client = client()
        .without_inviting(GAMES)
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(GAMES, "Games"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    right_click(&mut shell, "Games");
    assert!(shows(&shell, room_menu::COPY_LINK));
    assert!(!shows(&shell, room_menu::INVITE));
    right_click(&mut shell, "General");
    assert!(shows(&shell, room_menu::INVITE));
}

#[test]
fn leave_opens_its_card_and_closes_the_menu() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::LEAVE);
    assert!(shows(&shell, "Leave Games?"));
    assert!(!shows(&shell, room_menu::FAVOURITE), "the menu stayed open");
}

#[test]
fn a_refused_mark_says_so_on_the_menu() {
    let (mut shell, server) = listed();
    server.fail_next(Operation::TagRoom, "down");
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::FAVOURITE);
    assert!(shows(
        &shell,
        "Moving the room in the list failed. The log has details."
    ));
}

#[test]
fn escape_and_a_click_elsewhere_close_the_menu() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, room_menu::FAVOURITE), "Escape left it open");

    right_click(&mut shell, "Games");
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        // The list builds its rows, and with them the menu, once it is looked at.
        assert!(ui.find(room_menu::FAVOURITE).is_ok(), "the menu is closed");
        ui.point_at(iced::Point::new(700.0, 20.0));
        let _ = ui.simulate(iced_test::simulator::click());
        ui.into_messages().collect()
    };
    assert!(messages.contains(&Message::RoomMenu(RoomMenuMsg::Close)));
}

#[test]
fn the_menu_key_opens_the_menu_of_the_row_with_the_focus() {
    let (mut shell, _) = listed();
    let mut keys = Keyboard::new();
    let row: &'static str = Box::leak(room_menu::row_id(&RoomId::new(GAMES)).into_boxed_str());
    for key in [Key::Menu, Key::ShiftF10] {
        keys.focus(shell.view(), row);
        let pressed = keys.press(shell.view(), key);
        let open = Message::RoomMenu(RoomMenuMsg::OpenByKey(RoomId::new(GAMES)));
        assert_eq!(pressed, vec![open.clone()], "{key:?}");
        send(&mut shell, open);
        keys.focus(shell.view(), room_menu::FIRST_LINE);
        assert_eq!(
            keys.press(shell.view(), Key::Enter),
            vec![Message::RoomMenu(RoomMenuMsg::MarkUnread)],
            "the menu's first line did not take the focus"
        );
        send(&mut shell, Message::RoomMenu(RoomMenuMsg::Close));
    }
}

#[test]
fn an_archived_room_leaves_the_list_and_comes_back_from_the_archived_one() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::ARCHIVE);
    assert!(!shows(&shell, "Games"));

    let pick = |filter| Message::RoomFilter(FilterMsg::Pick(filter));
    send(&mut shell, pick(RoomFilter::Archived));
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::UNARCHIVE);
    assert!(!shows(&shell, "Games"));
    send(&mut shell, pick(RoomFilter::All));
    assert!(shows(&shell, "Games"));
}

#[test]
fn the_open_room_closes_from_its_menu_and_opens_again() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    assert!(
        !shows(&shell, room_menu::CLOSE_ROOM),
        "Games is not on screen"
    );
    send(&mut shell, Message::RoomMenu(RoomMenuMsg::Close));

    click(&mut shell, "Games");
    assert!(!shows(&shell, "Pick a room."));
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::CLOSE_ROOM);
    assert!(shows(&shell, "Pick a room."), "the room is still on screen");
    assert!(!shows(&shell, room_menu::CLOSE_ROOM), "the menu stayed open");
    assert_eq!(order(&mut shell), ["General", "Games"], "it is still listed");

    click(&mut shell, "Games");
    assert!(!shows(&shell, "Pick a room."));
}

#[test]
fn a_room_goes_under_a_new_heading_and_out_of_it() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::OWN_SECTION);
    assert!(!shows(&shell, room_menu::FAVOURITE), "both pages show");
    let typed = RoomMenuMsg::NewSection("Play".to_owned());
    send(&mut shell, Message::RoomMenu(typed));
    click(&mut shell, room_menu::ADD_SECTION);
    assert!(shows(&shell, "Play"), "no heading");
    assert!(!shows(&shell, room_menu::ADD_SECTION), "the menu stayed open");

    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::OWN_SECTION);
    click(&mut shell, room_menu::NO_SECTION);
    assert!(!shows(&shell, "Play"));
}

#[test]
fn a_link_to_a_room_shows_as_a_code_to_scan() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    click(&mut shell, room_menu::SHOW_CODE);
    assert!(shows(&shell, room_menu::SCAN), "no code");
    assert!(!shows(&shell, room_menu::FAVOURITE), "both pages show");
    click(&mut shell, "Back");
    assert!(!shows(&shell, room_menu::SCAN));
    assert!(shows(&shell, room_menu::FAVOURITE));

    let failed = RoomMenuMsg::Code(RoomId::new(GAMES), Err(PermalinkFailed::Unreachable));
    let show = Message::RoomMenu(RoomMenuMsg::ShowCode(RoomId::new(GAMES)));
    drop(shell.update(show));
    send(&mut shell, Message::RoomMenu(failed));
    assert!(!shows(&shell, room_menu::SCAN), "a code without a link");
    assert!(shows(&shell, room_menu::FAVOURITE), "it does not go back");
}

#[test]
fn a_code_that_comes_late_is_not_shown_in_the_menu_of_another_room() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    let show = Message::RoomMenu(RoomMenuMsg::ShowCode(RoomId::new(GAMES)));
    let made = shell.update(show);
    right_click(&mut shell, "General");
    support::run(&mut shell, made);
    assert!(!shows(&shell, room_menu::SCAN));
}

#[test]
fn favourites_move_up_and_down_from_the_menu() {
    let (mut shell, _) = listed();
    right_click(&mut shell, "Games");
    assert!(!shows(&shell, room_menu::MOVE_UP), "it is under no heading");
    click(&mut shell, room_menu::FAVOURITE);
    right_click(&mut shell, "General");
    click(&mut shell, room_menu::FAVOURITE);
    assert!(above(&shell, "General", "Games"));

    right_click(&mut shell, "Games");
    assert!(!shows(&shell, room_menu::MOVE_DOWN), "it is the last");
    click(&mut shell, room_menu::MOVE_UP);
    assert!(!shows(&shell, room_menu::MOVE_UP), "the menu stayed open");
    assert!(above(&shell, "Games", "General"));
}

/// Whether the row `first` is drawn above the row `second`.
fn above(shell: &Shell<FakeCore>, first: &str, second: &str) -> bool {
    let mut ui = simulator(shell.view());
    let mut top = |label: &str| {
        let row = ui.find(label);
        row.unwrap_or_else(|error| panic!("no row {label:?}: {error:?}"))
            .bounds()
            .y
    };
    top(first) < top(second)
}
