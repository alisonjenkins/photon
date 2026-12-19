//! The composer: writing in the open room, sending, and each room keeping its own draft.

mod support;

use iced::widget::text_editor::{Action, Edit};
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
    use elementium_client::fake::Operation;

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
    assert!(shows(&shell, "Replying to Bob"), "the reply is not named");
    type_text(&mut shell, "yes please");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "yes please"), "the answer is not shown");
    assert!(
        shows(&shell, "Bob: hello there"),
        "the answer does not quote Bob"
    );
    assert!(
        !shows(&shell, "Replying to Bob"),
        "the reply outlived its send"
    );
}

#[test]
fn deleting_an_own_message_asks_first_and_escape_keeps_it() {
    use photon_iced::cards::CardsMsg;
    use photon_iced::timeline::{ACTIONS_LABEL, DELETE_TITLE};

    let mut mine = support::message_from_bob("m1", "oops wrong room");
    if let elementium_client::ItemBody::Event(event) = &mut mine.body {
        event.sender.user_id = support::USER.to_owned();
        event.sender.display_name = Some("Alice".to_owned());
        event.send_state = Some(elementium_client::SendState::Sent);
    }
    let client = client().with_room(room(GENERAL, "General"), vec![mine]);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");

    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "Delete");
    assert!(shows(&shell, DELETE_TITLE), "no delete card");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, DELETE_TITLE), "Escape left the card open");
    assert!(
        shows(&shell, "oops wrong room"),
        "Escape deleted the message"
    );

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
