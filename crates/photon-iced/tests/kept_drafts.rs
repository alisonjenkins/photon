//! Drafts in the window: kept a moment after a change and at the end, brought back at the next
//! start, and marked in the room list.
#![allow(clippy::expect_used)]

mod support;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_client::ItemBody;
use photon_client::SendState;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::room_list::DRAFT;
use photon_iced::shell::KeptDraftsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shows;

fn two_rooms() -> FakeClient {
    let asked = support::message_from_bob("ask", "Lunch?");
    client()
        .with_room(room("!general:example.org", "General"), vec![asked])
        .with_room(room("!random:example.org", "Random"), Vec::new())
}

/// One launch of the app, with General open.
fn launch(client: &FakeClient) -> Shell<FakeCore> {
    let mut shell = support::shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        let edit = Action::Edit(Edit::Insert(c));
        send(shell, Message::Composer(ComposerMsg::Edit(edit)));
    }
}

#[test]
fn a_draft_is_back_after_a_restart() {
    let client = two_rooms();
    let mut shell = launch(&client);
    write(&mut shell, "On my way");
    send(&mut shell, Message::KeptDrafts(KeptDraftsMsg::Due));

    let mut shell = launch(&client);
    assert_eq!(shell.gui().composer_area().text(), "On my way");
    assert!(!shows(&shell, DRAFT), "the open room needs no mark");
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, DRAFT), "the room with a draft has no mark");
}

#[test]
fn closing_the_window_keeps_what_was_just_written() {
    let client = two_rooms();
    let mut shell = launch(&client);
    write(&mut shell, "Almost lost");
    send(&mut shell, Message::Quit);
    assert!(client.kept_drafts().expect("signed in").is_some());
}

#[test]
fn a_message_being_edited_is_not_kept_as_a_draft() {
    let mut mine = support::message_from_bob("mine", "Sent already");
    if let ItemBody::Event(event) = &mut mine.body {
        support::USER.clone_into(&mut event.sender.user_id);
        event.send_state = Some(SendState::Sent);
    }
    let client = client().with_room(room("!general:example.org", "General"), vec![mine]);
    let mut shell = launch(&client);
    send(&mut shell, Message::Composer(ComposerMsg::EditLast));
    assert!(
        shows(&shell, "Editing: Sent already"),
        "nothing is being edited"
    );
    send(&mut shell, Message::KeptDrafts(KeptDraftsMsg::Due));
    assert_eq!(client.kept_drafts().expect("signed in"), None);
}
