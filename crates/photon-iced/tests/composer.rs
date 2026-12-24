//! The composer: writing in the open room, sending, and each room keeping its own draft.

#![allow(clippy::expect_used)]

mod support;

use iced::widget::text_editor::{Action, Edit};
use photon_api::settings::{Edit as SettingEdit, SettingsApi};
use photon_iced::composer::ComposerMsg;
use photon_iced::shell::Message;
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

fn type_text(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, text: &str) {
    for c in text.chars() {
        send(
            shell,
            Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Insert(c)))),
        );
    }
}

fn open(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, name: &str) {
    click(shell, name);
    send(shell, Message::CoreChanged);
}

#[test]
fn enter_sends_the_message_and_empties_the_field() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");

    type_text(&mut shell, "  lunch at noon? ");
    assert_eq!(client.typing_sent(GENERAL), Some(true), "no typing notice");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert!(
        shows(&shell, "lunch at noon?"),
        "the sent message is not shown"
    );
    let composer = shell_composer_text(&mut shell);
    assert_eq!(composer, "", "the field keeps the sent text");
    assert_eq!(
        client.typing_sent(GENERAL),
        Some(false),
        "typing did not end"
    );
}

#[test]
fn a_blank_message_is_not_sent() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");

    type_text(&mut shell, "   ");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, "Sending…"), "a blank send started");
    assert_eq!(shell_composer_text(&mut shell), "   ");
}

#[test]
fn each_room_keeps_its_own_draft() {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room(room(RANDOM, "Random"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);

    open(&mut shell, "General");
    type_text(&mut shell, "for general");
    open(&mut shell, "Random");
    assert_eq!(
        shell_composer_text(&mut shell),
        "",
        "the draft followed to Random"
    );
    type_text(&mut shell, "for random");
    open(&mut shell, "General");

    assert_eq!(shell_composer_text(&mut shell), "for general");
}

#[test]
fn a_failed_send_keeps_the_text_and_says_why() {
    use photon_client::fake::Operation;

    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");

    type_text(&mut shell, "hello");
    client.fail_next(Operation::SendMessage, "offline");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert_eq!(shell_composer_text(&mut shell), "hello");
    assert!(
        shows(&shell, "Sending the message failed. The log has details."),
        "the failure is not shown"
    );
}

fn shell_composer_text(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>) -> String {
    shell.gui().composer_area().text()
}

#[test]
fn reply_sends_an_answer_that_quotes_the_message() {
    use photon_iced::timeline::ACTIONS_LABEL;

    let client = client().with_room(
        room(GENERAL, "General"),
        vec![support::message_from_bob("m1", "hello there")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");

    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Reply");
    assert!(shows(&shell, "Replying to Bob: hello there"), "the reply is not named");
    type_text(&mut shell, "yes please");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "yes please"), "the answer is not shown");
    assert!(
        shows(&shell, "Bob: hello there"),
        "the answer does not quote Bob"
    );
    assert!(
        !shows(&shell, "Replying to Bob: hello there"),
        "the reply outlived its send"
    );
}

#[test]
fn a_reply_stays_with_its_room_and_cancel_drops_it() {
    use photon_iced::timeline::ACTIONS_LABEL;

    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![support::message_from_bob("m1", "hello there")],
        )
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Reply");

    open(&mut shell, "Random");
    assert!(
        !shows(&shell, "Replying to Bob: hello there"),
        "the reply followed to another room"
    );
    open(&mut shell, "General");
    assert!(
        shows(&shell, "Replying to Bob: hello there"),
        "the reply did not come back with its room"
    );

    click(&mut shell, "Cancel reply");
    assert!(!shows(&shell, "Replying to Bob: hello there"), "cancel kept it");
    open(&mut shell, "Random");
    open(&mut shell, "General");
    assert!(
        !shows(&shell, "Replying to Bob: hello there"),
        "the cancelled reply came back"
    );
}

#[test]
fn deleting_an_own_message_asks_first_and_escape_keeps_it() {
    use photon_iced::cards::CardsMsg;
    use photon_iced::timeline::{ACTIONS_LABEL, DELETE_TITLE};

    let mut shell = with_own_message("oops wrong room");

    // The row's "⋯" opens its bar, and the bar's "⋯" its menu.
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Delete");
    assert!(shows(&shell, DELETE_TITLE), "no delete card");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, DELETE_TITLE), "Escape left the card open");
    assert!(
        shows(&shell, "oops wrong room"),
        "Escape deleted the message"
    );

    // The pointer is still on the row, so its bar shows: its "⋯" opens the menu.
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Delete");
    click(&mut shell, "Delete");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, DELETE_TITLE), "the card outlived its Delete");
    assert!(
        !shows(&shell, "oops wrong room"),
        "the message was not deleted"
    );
}

/// A shell signed in with General open, which holds this account's sent message `body`.
fn with_own_message(body: &str) -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let mut mine = support::message_from_bob("m1", body);
    if let photon_client::ItemBody::Event(event) = &mut mine.body {
        support::USER.clone_into(&mut event.sender.user_id);
        event.sender.display_name = Some("Alice".to_owned());
        event.send_state = Some(photon_client::SendState::Sent);
    }
    let client = client().with_room(room(GENERAL, "General"), vec![mine]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    shell
}

#[test]
fn editing_an_own_message_sends_the_new_text_in_its_place() {
    use photon_iced::timeline::ACTIONS_LABEL;

    let mut shell = with_own_message("lunch at 12?");
    // The row's "⋯" opens its bar, and the bar's "⋯" its menu.
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Edit");
    assert!(
        shows(&shell, "Editing: lunch at 12?"),
        "the edit is not named"
    );
    assert_eq!(shell_composer_text(&mut shell), "lunch at 12?");

    send(
        &mut shell,
        Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Backspace))),
    );
    send(
        &mut shell,
        Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Backspace))),
    );
    type_text(&mut shell, "?");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "lunch at 1?"), "the new text is not shown");
    assert!(
        shows(&shell, "(edited)"),
        "the message is not marked edited"
    );
    assert!(
        !shows(&shell, "lunch at 12?"),
        "the old text is still shown"
    );
    assert!(
        !shows(&shell, "Editing: lunch at 12?"),
        "the edit outlived its send"
    );
    assert_eq!(
        shell_composer_text(&mut shell),
        "",
        "the field kept the text"
    );
}

#[test]
fn up_in_the_empty_field_edits_the_last_message_and_escape_drops_it() {
    let mut shell = with_own_message("lunch at 12?");

    send(&mut shell, Message::Composer(ComposerMsg::EditLast));
    assert!(
        shows(&shell, "Editing: lunch at 12?"),
        "Up did not start an edit"
    );
    assert_eq!(shell_composer_text(&mut shell), "lunch at 12?");

    send(&mut shell, Message::Composer(ComposerMsg::CancelEdit));
    assert!(!shows(&shell, "Editing: lunch at 12?"), "the edit stayed");
    assert_eq!(
        shell_composer_text(&mut shell),
        "",
        "the field kept the text"
    );
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "lunch at 12?"),
        "the cancelled edit changed the message"
    );
}

#[test]
fn deleting_the_message_being_edited_leaves_the_text_to_send_as_a_new_message() {
    use photon_iced::composer::EDITED_DELETED;
    use photon_iced::timeline::ACTIONS_LABEL;

    let mut shell = with_own_message("@s");
    send(&mut shell, Message::Composer(ComposerMsg::EditLast));
    type_text(&mut shell, "ee above");

    // The row's "⋯" opens its bar, and the bar's "⋯" its menu.
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Delete");
    click(&mut shell, "Delete");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Editing: @s"), "the edit outlived its message");
    assert_eq!(shell_composer_text(&mut shell), "@see above");
    assert!(shows(&shell, EDITED_DELETED), "nothing says what happened");

    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "@see above"), "the text was not sent");
    assert!(!shows(&shell, EDITED_DELETED), "the notice outlived the send");
    assert_eq!(shell_composer_text(&mut shell), "");
}

#[test]
fn turning_off_enter_sends_reaches_the_field() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let (mut shell, core, _port) = support::shell_core_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    let breaks = |shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>| {
        shell.gui().composer_area().key_state(false).enter_breaks
    };
    assert!(!breaks(&mut shell));

    core.edit_setting("appearance", "enter-sends", SettingEdit::Toggle(false))
        .expect("it is taken");
    send(&mut shell, Message::CoreChanged);

    assert!(breaks(&mut shell));
}
