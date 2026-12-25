//! Acting on the messages of a thread: over the room it is in, and in a window of its own while
//! another room is open.

#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use iced_test::simulator;
use photon_api::saved::SavedApi;
use photon_client::ItemBody;
use photon_client::SendState;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::emoji_picker::EmojiPickerMsg;
use photon_iced::emoji_picker::PICKER_TITLE;
use photon_iced::forward;
use photon_iced::pins::PIN;
use photon_iced::remind::REMIND_ME;
use photon_iced::saved::SAVE;
use photon_iced::selection::SELECT;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::source;
use photon_iced::thread_window::OPEN;
use photon_iced::thread_window::ThreadWindowMsg;
use photon_iced::timeline::DELETE_TITLE;
use photon_iced::timeline::EDITED;
use photon_iced::timeline::FORWARD;
use photon_iced::timeline::REPLY_IN_THREAD;
use photon_iced::timeline::TimelineMsg;
use photon_iced::timeline::UNREAD_FROM;
use photon_iced::timeline::VIEW_SOURCE;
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

/// A shell in General with the thread of "plans?" open, which has "friday" from Bob and
/// "saturday" from this account.
fn in_a_thread() -> (Shell<FakeCore>, FakeClient) {
    let mut root = message_from_bob("m1", "plans?");
    let mut bobs = message_from_bob("m2", "friday");
    let mut own = message_from_bob("m3", "saturday");
    if let ItemBody::Event(event) = &mut root.body {
        event.thread_replies = 2;
    }
    for reply in [&mut bobs, &mut own] {
        if let ItemBody::Event(event) = &mut reply.body {
            event.thread_root = Some("$m1".to_owned());
        }
    }
    if let ItemBody::Event(event) = &mut own.body {
        support::USER.clone_into(&mut event.sender.user_id);
        event.send_state = Some(SendState::Sent);
    }
    let client = client()
        .with_room(room(GENERAL, "General"), vec![root, bobs, own])
        .with_room(room(GAMES, "Games"), vec![message_from_bob("g1", "chess")]);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "2 replies");
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

/// The same, with the thread in its window and the room Games open in the main one.
fn in_its_window() -> (Shell<FakeCore>, FakeClient, window::Id) {
    let (mut shell, client) = in_a_thread();
    click(&mut shell, OPEN);
    let id = shell.gui().thread_window().id().expect("a window");
    click(&mut shell, "Games");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "chess"));
    (shell, client, id)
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

fn menu(row: &str) -> TimelineMsg {
    TimelineMsg::ToggleMenu(Arc::from(row))
}

const fn in_window(message: TimelineMsg) -> Message {
    Message::ThreadWindow(ThreadWindowMsg::Timeline(message))
}

fn write(at: impl Fn(ComposerMsg) -> Message, shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        send(shell, at(ComposerMsg::Edit(Action::Edit(Edit::Insert(c)))));
    }
}

const fn window_field(message: ComposerMsg) -> Message {
    Message::ThreadWindow(ThreadWindowMsg::Composer(message))
}

#[test]
fn a_reply_is_reacted_to_edited_and_deleted_in_its_thread() {
    let (mut shell, _) = in_a_thread();

    let bar = TimelineMsg::ToggleActions(Arc::from("m2"));
    send(&mut shell, Message::Timeline(bar));
    click(&mut shell, THUMB);
    assert!(shows(&shell, &format!("{THUMB} 1")), "no reaction shows");

    send(&mut shell, Message::Composer(ComposerMsg::EditLast));
    assert!(shows(&shell, "Editing: saturday"));
    write(Message::Composer, &mut shell, "!");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    assert!(shows(&shell, "saturday!"), "the edit did not go through");
    assert!(shows(&shell, EDITED));

    send(&mut shell, Message::Timeline(menu("m3")));
    click(&mut shell, "Delete");
    assert!(shows(&shell, DELETE_TITLE));
    click(&mut shell, "Delete");
    assert!(!shows(&shell, "saturday!"), "it was not deleted");
}

#[test]
fn a_thread_offers_only_what_works_there() {
    let (mut shell, _) = in_a_thread();
    send(&mut shell, Message::Timeline(menu("m2")));

    assert!(shows(&shell, FORWARD) && shows(&shell, REMIND_ME));
    for room_only in ["Reply", REPLY_IN_THREAD, UNREAD_FROM, SELECT] {
        assert!(!shows(&shell, room_only), "{room_only} is offered");
    }

    let (mut shell, _, id) = in_its_window();
    send(&mut shell, in_window(menu("m2")));
    assert!(window_shows(&shell, id, FORWARD));
    assert!(!window_shows(&shell, id, PIN), "it would pin in the open room");
}

#[test]
fn a_reaction_from_the_window_reaches_the_threads_room() {
    let (mut shell, _, id) = in_its_window();

    send(&mut shell, in_window(menu("m2")));
    click_in(&mut shell, id, THUMB);

    assert!(window_shows(&shell, id, &format!("{THUMB} 1")));
}

#[test]
fn an_emoji_is_picked_for_a_reaction_on_a_card_in_the_window() {
    let (mut shell, _, id) = in_its_window();

    send(&mut shell, in_window(menu("m2")));
    click_in(&mut shell, id, "+");
    assert!(window_shows(&shell, id, PICKER_TITLE));
    assert!(!shows(&shell, PICKER_TITLE), "it opened over the other room");

    let pick = EmojiPickerMsg::Pick("\u{1f980}");
    send(&mut shell, Message::ThreadWindow(ThreadWindowMsg::Reaction(pick)));
    assert!(!window_shows(&shell, id, PICKER_TITLE));
    assert!(window_shows(&shell, id, "\u{1f980} 1"));
}

#[test]
fn a_reply_is_edited_in_the_windows_field() {
    let (mut shell, _, id) = in_its_window();

    send(&mut shell, in_window(menu("m3")));
    click_in(&mut shell, id, "Edit");
    assert!(window_shows(&shell, id, "Editing: saturday"));
    assert!(!shows(&shell, "Editing: saturday"), "the main field took it");
    write(window_field, &mut shell, "!");
    send(&mut shell, window_field(ComposerMsg::Send));

    assert!(window_shows(&shell, id, "saturday!"));
    assert!(!window_shows(&shell, id, "Editing: saturday"));
    assert_eq!(shell.gui().thread_window().composer.text(), "");
}

#[test]
fn an_edit_in_the_window_can_be_dropped() {
    let (mut shell, _, id) = in_its_window();
    send(&mut shell, window_field(ComposerMsg::EditLast));
    assert!(window_shows(&shell, id, "Editing: saturday"));

    click_in(&mut shell, id, "Cancel edit");

    assert!(!window_shows(&shell, id, "Editing: saturday"));
    assert_eq!(shell.gui().thread_window().composer.text(), "");
}

#[test]
fn a_reply_is_deleted_on_a_card_in_the_window() {
    let (mut shell, _, id) = in_its_window();

    send(&mut shell, in_window(menu("m3")));
    click_in(&mut shell, id, "Delete");
    assert!(window_shows(&shell, id, DELETE_TITLE));
    assert!(!shows(&shell, DELETE_TITLE), "the main window asks");
    send(&mut shell, Message::Escape(id));
    assert!(!window_shows(&shell, id, DELETE_TITLE), "Escape left the card");
    assert!(window_shows(&shell, id, "saturday"));

    send(&mut shell, in_window(menu("m3")));
    click_in(&mut shell, id, "Delete");
    click_in(&mut shell, id, "Delete");
    assert!(!window_shows(&shell, id, "saturday"), "it was not deleted");
}

#[test]
fn a_reply_saved_from_the_window_is_saved_in_its_own_room() {
    let (mut shell, client, id) = in_its_window();

    send(&mut shell, in_window(menu("m2")));
    click_in(&mut shell, id, SAVE);

    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let saved = runtime.block_on(client.saved_refs()).expect("the list");
    let rooms: Vec<_> = saved.iter().map(|saved| saved.room_id.as_str()).collect();
    assert_eq!(rooms, [GENERAL]);
    assert!(!shell.core().saved().snapshot().open);
}

#[test]
fn forwarding_and_the_source_open_in_the_main_window() {
    let (mut shell, _, id) = in_its_window();

    send(&mut shell, in_window(menu("m2")));
    click_in(&mut shell, id, FORWARD);
    assert!(shows(&shell, forward::TITLE));
    click(&mut shell, "Done");

    send(&mut shell, in_window(menu("m2")));
    click_in(&mut shell, id, VIEW_SOURCE);
    assert!(shows(&shell, source::TITLE));
    assert!(!shows(&shell, source::FAILED), "asked of the wrong room");
}
