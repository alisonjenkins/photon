//! A thread in a window of its own: moving it there, reading and answering it from another
//! room, and closing it. No window is opened; the shell only records which one it asked for.

#![allow(clippy::expect_used)]

mod support;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use iced_test::simulator;
use photon_api::drafts::DraftsApi;
use photon_api::rooms::RoomsApi;
use photon_client::ItemBody;
use photon_client::RoomMember;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::thread_window::FIELD_ID;
use photon_iced::thread_window::NO_COMMANDS;
use photon_iced::thread_window::OPEN;
use photon_iced::thread_window::ThreadWindowMsg;
use photon_iced::timeline::CLOSE_THREAD;
use support::click;
use support::client;
use support::keyboard::Key;
use support::keyboard::Keyboard;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const GAMES: &str = "!games:example.org";

fn member(user: &str, name: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
    }
}

/// A shell in General with the thread of "plans?", which has the reply "friday", open.
fn in_a_thread() -> Shell<FakeCore> {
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
        .with_room(room(GAMES, "Games"), vec![message_from_bob("g1", "chess")])
        .with_members(
            GENERAL,
            vec![member("@alan:example.org", "Alan"), member("@albert:example.org", "Albert")],
        );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "1 reply");
    send(&mut shell, Message::CoreChanged);
    shell
}

/// The same, with the thread moved to its window.
fn moved() -> (Shell<FakeCore>, window::Id) {
    let mut shell = in_a_thread();
    click(&mut shell, OPEN);
    send(&mut shell, Message::CoreChanged);
    let id = shell.gui().thread_window().id().expect("a window");
    (shell, id)
}

fn window_shows(shell: &Shell<FakeCore>, id: window::Id, text: &str) -> bool {
    simulator(shell.view_of(id)).find(text).is_ok()
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        let edit = ComposerMsg::Edit(Action::Edit(Edit::Insert(c)));
        send(
            shell,
            Message::ThreadWindow(ThreadWindowMsg::Composer(edit)),
        );
    }
}

fn answer(shell: &mut Shell<FakeCore>) {
    let message = ThreadWindowMsg::Composer(ComposerMsg::Send);
    send(shell, Message::ThreadWindow(message));
    send(shell, Message::CoreChanged);
}

#[test]
fn the_thread_moves_to_its_window_and_the_room_comes_back() {
    let (shell, id) = moved();

    assert!(window_shows(&shell, id, "friday"));
    assert!(
        !shows(&shell, CLOSE_THREAD),
        "the thread stayed in the main window"
    );
    assert!(shows(&shell, "1 reply"), "the room did not come back");
    assert_eq!(shell.title(id), "Thread in General \u{b7} Photon");
}

#[test]
fn it_is_answered_while_another_room_is_open() {
    let (mut shell, id) = moved();
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "chess"));

    write(&mut shell, "saturday");
    answer(&mut shell);

    assert!(window_shows(&shell, id, "friday"));
    assert!(
        window_shows(&shell, id, "saturday"),
        "the answer is not in the thread"
    );
    assert!(
        !shows(&shell, "saturday"),
        "the answer went to the open room"
    );
    let gui = shell.gui();
    assert_eq!(gui.thread_window().composer.text(), "");
}

#[test]
fn both_windows_keep_their_own_words() {
    let (mut shell, _) = moved();
    let edit = ComposerMsg::Edit(Action::Edit(Edit::Insert('r')));
    send(&mut shell, Message::Composer(edit));

    write(&mut shell, "t");

    assert_eq!(shell.gui().thread_window().composer.text(), "t");
    assert_eq!(shell.gui().composer_area().text(), "r");
}

#[test]
fn a_command_is_not_sent_as_a_message() {
    let (mut shell, id) = moved();

    write(&mut shell, "/leave");
    answer(&mut shell);

    assert!(window_shows(&shell, id, NO_COMMANDS));
    assert_eq!(shell.gui().thread_window().composer.text(), "/leave");
}

#[test]
fn opening_the_same_thread_again_leaves_it_in_its_window() {
    let (mut shell, id) = moved();

    click(&mut shell, "1 reply");
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, CLOSE_THREAD), "the thread opened twice");
    assert_eq!(shell.gui().thread_window().id(), Some(id));
}

#[test]
fn closing_the_window_lets_the_thread_go_back_to_the_room() {
    let (mut shell, id) = moved();

    send(&mut shell, Message::CloseRequested(id));

    assert_eq!(shell.gui().thread_window().id(), None);
    click(&mut shell, "1 reply");
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, CLOSE_THREAD),
        "the thread does not open any more"
    );
}

#[test]
fn a_window_the_desktop_took_lets_the_thread_go() {
    let (mut shell, id) = moved();
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);

    send(&mut shell, Message::WindowClosed(id));

    assert_eq!(shell.gui().thread_window().id(), None);
    assert!(shows(&shell, "chess"));
}

/// Press `key` in the window's field, which takes the focus first.
fn press(shell: &mut Shell<FakeCore>, id: window::Id, key: Key) {
    let mut keyboard = Keyboard::new();
    keyboard.focus(shell.view_of(id), FIELD_ID);
    let messages = keyboard.press(shell.view_of(id), key);
    assert!(!messages.is_empty(), "{key:?} did nothing");
    for message in messages {
        send(shell, message);
    }
}

#[test]
fn a_name_is_picked_in_the_window_while_another_room_is_open() {
    let (mut shell, id) = moved();
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);

    write(&mut shell, "hi @al");
    send(&mut shell, Message::CoreChanged);

    assert!(window_shows(&shell, id, "@alan:example.org"));
    assert!(!shows(&shell, "@alan:example.org"), "the main window offers it too");

    let highlighted = |shell: &mut Shell<FakeCore>| {
        let list = &shell.gui().thread_window().mentions;
        list.highlighted().map(|member| member.name.to_string())
    };
    let first = highlighted(&mut shell);
    press(&mut shell, id, Key::Down);
    let second = highlighted(&mut shell).expect("a second name");
    assert_ne!(first.as_ref(), Some(&second), "Down moved nothing");
    press(&mut shell, id, Key::Enter);

    let window = shell.gui().thread_window();
    let draft = window.composer.draft().expect("a draft").clone();
    assert_eq!(window.composer.text(), format!("hi {second} "));
    let outgoing = shell.core().outgoing(&draft).expect("something to send");
    let mentions = outgoing.message.expect("a message").mentions;
    assert_eq!(mentions.len(), 1, "nobody is told");
    assert!(!window_shows(&shell, id, "@alan:example.org"), "the list stayed");
}

#[test]
fn escape_closes_the_list_and_enter_sends_again() {
    let (mut shell, id) = moved();
    write(&mut shell, "@al");
    send(&mut shell, Message::CoreChanged);
    assert!(window_shows(&shell, id, "@alan:example.org"));

    press(&mut shell, id, Key::Escape);
    assert!(!window_shows(&shell, id, "@alan:example.org"));

    press(&mut shell, id, Key::Enter);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(shell.gui().thread_window().composer.text(), "");
    assert!(window_shows(&shell, id, "@al"), "it was not sent");
}

#[test]
fn an_emoji_is_picked_in_the_window() {
    let (mut shell, id) = moved();

    write(&mut shell, ":thumbs");
    assert!(shell.gui().thread_window().suggesting());
    assert!(!shell.gui().suggesting(), "the main window offers it too");
    press(&mut shell, id, Key::Tab);

    let window = shell.gui().thread_window();
    assert!(window.composer.text().starts_with('\u{1f44d}'));
    assert!(!window.suggesting());
}

#[test]
fn a_closed_emoji_name_becomes_its_emoji_in_the_window() {
    let (mut shell, _) = moved();

    write(&mut shell, ":+1:");

    let text = shell.gui().thread_window().composer.text();
    assert!(text.starts_with('\u{1f44d}'), "{text}");
}

#[test]
fn typing_a_name_in_the_main_window_closes_the_list_in_the_other() {
    let (mut shell, id) = moved();
    write(&mut shell, "@al");
    send(&mut shell, Message::CoreChanged);
    assert!(window_shows(&shell, id, "@alan:example.org"));

    let edit = ComposerMsg::Edit(Action::Edit(Edit::Insert('@')));
    send(&mut shell, Message::Composer(edit));
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "@alan:example.org"));
    assert!(!window_shows(&shell, id, "@alan:example.org"));
}

/// Someone answers in the thread, which marks the room.
fn a_new_reply(shell: &mut Shell<FakeCore>) {
    let port = shell.core().port();
    port.deliver_reply(GENERAL, "$m1", message_from_bob("m3", "or sunday"));
    port.mark_thread_unread(GENERAL, "$m1");
    send(shell, Message::CoreChanged);
}

/// How many threads of General the list says have unread replies.
fn unread_threads(shell: &mut Shell<FakeCore>) -> u32 {
    send(shell, Message::CoreChanged);
    let rows = shell.core().room_list().snapshot();
    let row = rows.iter().find(|row| row.id.as_str() == GENERAL);
    row.expect("the room is listed").unread_threads
}

#[test]
fn a_new_reply_shows_on_the_threads_button_until_the_thread_is_opened() {
    let mut shell = in_a_thread();
    click(&mut shell, CLOSE_THREAD);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Threads"));

    a_new_reply(&mut shell);
    assert!(shows(&shell, "Threads (1 unread)"));

    click(&mut shell, "1 reply");
    click(&mut shell, CLOSE_THREAD);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Threads"));
}

#[test]
fn the_open_thread_is_read_only_while_the_window_has_the_focus() {
    let mut shell = in_a_thread();
    send(&mut shell, Message::WindowFocused(false));
    a_new_reply(&mut shell);
    assert_eq!(unread_threads(&mut shell), 1);

    send(&mut shell, Message::WindowFocused(true));

    assert_eq!(unread_threads(&mut shell), 0);
}

#[test]
fn the_thread_is_read_in_its_window_while_that_has_the_focus() {
    let (mut shell, _) = moved();
    a_new_reply(&mut shell);
    assert_eq!(unread_threads(&mut shell), 1, "read without the focus");

    send(&mut shell, Message::ThreadWindowFocused(true));

    assert_eq!(unread_threads(&mut shell), 0);
}
