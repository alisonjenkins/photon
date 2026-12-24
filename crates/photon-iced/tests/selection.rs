//! Picking several messages and copying them as one text.
#![allow(clippy::expect_used)]

mod support;

use iced::futures::StreamExt as _;
use iced_test::core::clipboard::Content;
use iced_test::runtime::Action;
use iced_test::runtime::clipboard;
use iced_test::runtime::task;
use photon_api::EventId;
use photon_api::delete_several::SomeNotDeleted;
use photon_client::ItemBody;
use photon_client::SendState;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::selection::COPY_SELECTED;
use photon_iced::selection::DELETE_SELECTED;
use photon_iced::selection::DELETE_THEM;
use photon_iced::selection::KEEP_THEM;
use photon_iced::selection::NONE_DELETABLE;
use photon_iced::selection::SELECT;
use photon_iced::selection::SelectionMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// General open, with three messages of Bob's.
fn opened() -> Shell<FakeCore> {
    let said = ["one", "two", "three"].map(|body| message_from_bob(body, body));
    let client = client()
        .with_room(room(GENERAL, "General"), said.to_vec())
        .with_room(room(RANDOM, "Random"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

/// Bob's message as if this account had sent it.
fn own(id: &str) -> TimelineItem {
    let mut item = message_from_bob(id, id);
    if let ItemBody::Event(event) = &mut item.body {
        event.send_state = Some(SendState::Sent);
    }
    item
}

/// General open with two messages of one's own and one of Bob's, all three picked.
fn picked() -> (Shell<FakeCore>, FakeClient) {
    let said = vec![own("one"), message_from_bob("two", "two"), own("three")];
    let client = client().with_room(room(GENERAL, "General"), said);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    select_first(&mut shell);
    toggle(&mut shell, "$two");
    toggle(&mut shell, "$three");
    (shell, client)
}

/// Pick through the first message's menu.
fn select_first(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Timeline(TimelineMsg::ToggleMenu("one".into())));
    click(shell, SELECT);
}

fn toggle(shell: &mut Shell<FakeCore>, event: &str) {
    let toggle = SelectionMsg::Toggle(EventId::new(event));
    send(shell, Message::Selection(toggle));
}

/// The text that Copy puts on the clipboard, if any.
fn copied(shell: &mut Shell<FakeCore>) -> Option<String> {
    let mut actions = task::into_stream(shell.update(Message::Selection(SelectionMsg::Copy)))?;
    iced::futures::executor::block_on(async {
        while let Some(action) = actions.next().await {
            if let Action::Clipboard(clipboard::Action::Write {
                content: Content::Text(text),
                ..
            }) = action
            {
                return Some(text);
            }
        }
        None
    })
}

#[test]
fn picked_messages_are_copied_as_one_text() {
    let mut shell = opened();
    select_first(&mut shell);
    assert!(shows(&shell, "1 message picked"));
    toggle(&mut shell, "$three");
    assert!(shows(&shell, "2 messages picked"));

    let text = copied(&mut shell).expect("something is copied");
    let lines: Vec<&str> = text.lines().filter(|line| line.starts_with('[')).collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines.iter().any(|line| line.ends_with("Bob: one")), "{text}");
    assert!(lines.iter().any(|line| line.ends_with("Bob: three")), "{text}");
    assert!(!shows(&shell, COPY_SELECTED), "the picking outlived the copy");
}

#[test]
fn a_message_picked_twice_is_left_out_and_nothing_picked_copies_nothing() {
    let mut shell = opened();
    select_first(&mut shell);
    toggle(&mut shell, "$one");
    assert!(shows(&shell, "Tick the messages to copy or delete"));
    assert_eq!(copied(&mut shell), None);
}

#[test]
fn leaving_the_room_ends_the_picking() {
    let mut shell = opened();
    select_first(&mut shell);
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "1 message picked"));
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "1 message picked"));
}

#[test]
fn picked_messages_are_deleted_once_the_user_says_so() {
    let (mut shell, client) = picked();
    click(&mut shell, DELETE_SELECTED);
    assert!(shows(&shell, "Delete 2 messages?"));
    assert!(shows(&shell, "You picked 3. You can't delete the others."));
    assert!(client.delete_reasons().is_empty(), "it did not wait");
    let reason = SelectionMsg::Reason("a mix-up".to_owned());
    send(&mut shell, Message::Selection(reason));
    click(&mut shell, DELETE_THEM);
    let deleted: Vec<_> = client.delete_reasons();
    let why = Some("a mix-up".to_owned());
    let one_by_one = ["$one", "$three"].map(|event| (event.to_owned(), why.clone()));
    assert_eq!(deleted, one_by_one);
    assert!(!shows(&shell, DELETE_THEM));
    assert!(!shows(&shell, COPY_SELECTED), "the picking outlived the delete");
}

#[test]
fn keeping_them_goes_back_to_picking() {
    let (mut shell, client) = picked();
    click(&mut shell, DELETE_SELECTED);
    click(&mut shell, KEEP_THEM);
    assert!(!shows(&shell, DELETE_THEM));
    assert!(shows(&shell, "3 messages picked"));
    assert!(client.delete_reasons().is_empty());
}

#[test]
fn messages_of_others_are_not_offered_and_a_refusal_is_told() {
    let mut shell = opened();
    select_first(&mut shell);
    click(&mut shell, DELETE_SELECTED);
    assert!(shows(&shell, NONE_DELETABLE));
    assert!(!shows(&shell, DELETE_THEM));

    let (mut shell, client) = picked();
    client.fail_next(Operation::Redact, "no");
    click(&mut shell, DELETE_SELECTED);
    click(&mut shell, DELETE_THEM);
    assert!(shows(&shell, SomeNotDeleted::Messages.text()));
}
