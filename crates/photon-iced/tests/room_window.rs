//! A whole room in a window of its own, while the main window shows another.

#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use iced_test::simulator;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::room_window::RoomWindowApi;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::pins::PIN;
use photon_iced::saved::SAVE;
use photon_iced::selection::SELECT;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::thread_window::OPEN;
use photon_iced::thread_window::ThreadWindowMsg;
use photon_iced::timeline::CLOSE_THREAD;
use photon_iced::timeline::REPLY_IN_THREAD;
use photon_iced::timeline::TimelineMsg;
use photon_iced::timeline::UNREAD_FROM;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const GAMES: &str = "!games:example.org";
const THUMB: &str = "\u{1f44d}";

/// A shell in General, where "plans?" has one reply in its thread, "friday".
fn in_a_room() -> Shell<FakeCore> {
    let mut root = message_from_bob("m1", "plans?");
    if let ItemBody::Event(event) = &mut root.body {
        event.thread_replies = 1;
    }
    let mut reply = message_from_bob("m2", "friday");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$m1".to_owned());
    }
    let client = client()
        .with_room(room(GENERAL, "General"), vec![root, reply])
        .with_room(room(GAMES, "Games"), vec![message_from_bob("g1", "chess")]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

/// The same, with General in its window and Games open in the main one.
fn in_its_window() -> (Shell<FakeCore>, window::Id) {
    let mut shell = in_a_room();
    click(&mut shell, OPEN);
    let id = shell.gui().room_window().id().expect("a window");
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "chess"));
    (shell, id)
}

fn window_shows(shell: &Shell<FakeCore>, id: window::Id, text: &str) -> bool {
    simulator(shell.view_of(id)).find(text).is_ok()
}

/// Click what shows `label` in window `id`.
fn click_in(shell: &mut Shell<FakeCore>, id: window::Id, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view_of(id));
        assert!(ui.click(label).is_ok(), "nothing to click labelled {label:?}");
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

const fn field(message: ComposerMsg) -> Message {
    Message::RoomWindow(ThreadWindowMsg::Composer(message))
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        send(shell, field(ComposerMsg::Edit(Action::Edit(Edit::Insert(c)))));
    }
}

fn open_menu(shell: &mut Shell<FakeCore>, row: &str) {
    let menu = TimelineMsg::ToggleMenu(Arc::from(row));
    send(shell, Message::RoomWindow(ThreadWindowMsg::Timeline(menu)));
}

#[test]
fn the_room_moves_to_its_window_and_stays_when_another_opens() {
    let (shell, id) = in_its_window();

    assert!(window_shows(&shell, id, "plans?"));
    assert!(!shows(&shell, "plans?"));
    assert_eq!(shell.title(id), "General \u{b7} Photon");
}

/// No room is open in the main window then: its message box and call buttons are not for the
/// one that left, and what was typed goes with it.
#[test]
fn the_main_window_keeps_nothing_of_the_room() {
    let mut shell = in_a_room();
    send(&mut shell, Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Insert('x')))));
    assert_eq!(shell.gui().composer_area().text(), "x");

    click(&mut shell, OPEN);
    send(&mut shell, Message::CoreChanged);

    assert_eq!(shell.gui().open_room_id(), None);
    assert_eq!(shell.gui().composer_area().draft(), None);
    assert_eq!(shell.gui().room_window().composer.text(), "x");
}

#[test]
fn a_message_is_written_and_answered_there() {
    let (mut shell, id) = in_its_window();

    write(&mut shell, "hello");
    send(&mut shell, field(ComposerMsg::Send));
    assert!(window_shows(&shell, id, "hello"));
    assert!(!shows(&shell, "hello"), "it went to the open room");

    let bar = TimelineMsg::ToggleActions(Arc::from("m1"));
    send(&mut shell, Message::RoomWindow(ThreadWindowMsg::Timeline(bar)));
    click_in(&mut shell, id, "Reply");
    assert!(window_shows(&shell, id, "Cancel reply"));
    write(&mut shell, "friday");
    send(&mut shell, field(ComposerMsg::Send));

    assert!(!window_shows(&shell, id, "Cancel reply"));
    let rows = shell.core().kept_room().snapshot().rows.to_vec();
    let last = rows.last().expect("messages");
    assert_eq!((&*last.body, &last.quoted), ("friday", &Some(EventId::new("$m1"))));
}

#[test]
fn a_reply_can_be_called_off() {
    let (mut shell, id) = in_its_window();
    let bar = TimelineMsg::ToggleActions(Arc::from("m1"));
    send(&mut shell, Message::RoomWindow(ThreadWindowMsg::Timeline(bar)));
    click_in(&mut shell, id, "Reply");

    click_in(&mut shell, id, "Cancel reply");

    assert!(!window_shows(&shell, id, "Cancel reply"));
}

#[test]
fn a_message_is_acted_on_there_and_what_needs_the_open_room_is_not_offered() {
    let (mut shell, id) = in_its_window();
    let bar = TimelineMsg::ToggleActions(Arc::from("m1"));
    send(&mut shell, Message::RoomWindow(ThreadWindowMsg::Timeline(bar)));
    click_in(&mut shell, id, THUMB);
    assert!(window_shows(&shell, id, &format!("{THUMB} 1")));

    open_menu(&mut shell, "m1");
    for offered in [REPLY_IN_THREAD, SAVE] {
        assert!(window_shows(&shell, id, offered), "{offered}");
    }
    for left_out in [PIN, SELECT, UNREAD_FROM] {
        assert!(!window_shows(&shell, id, left_out), "{left_out}");
    }
}

#[test]
fn a_thread_of_the_room_opens_in_the_main_window() {
    let (mut shell, id) = in_its_window();

    click_in(&mut shell, id, "1 reply");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, CLOSE_THREAD));
    assert!(shows(&shell, "friday"));
    assert!(window_shows(&shell, id, "plans?"));
}

#[test]
fn picking_the_room_in_the_list_leaves_it_in_its_window() {
    let (mut shell, _) = in_its_window();

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    let open = shell.core().timeline().snapshot().room.clone();
    assert_eq!(open, Some(RoomId::new(GAMES)));
}

#[test]
fn the_room_is_read_only_while_its_window_has_the_focus() {
    let (mut shell, _) = in_its_window();
    let read = |shell: &Shell<FakeCore>| shell.core().kept_room().snapshot().read_up_to.clone();
    let before = read(&shell);
    let news = message_from_bob("m3", "saturday");
    shell.core().port().deliver(GENERAL, news);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(read(&shell), before, "read without the focus");

    send(&mut shell, Message::RoomWindowFocused(true));

    assert_eq!(read(&shell), Some(EventId::new("$m3")));
}

#[test]
fn closing_the_window_lets_the_room_open_in_the_main_one_again() {
    let (mut shell, id) = in_its_window();

    send(&mut shell, Message::CloseRequested(id));
    assert_eq!(shell.gui().room_window().id(), None);
    assert_eq!(shell.core().kept_room().snapshot().room, None);

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "plans?"));
}
