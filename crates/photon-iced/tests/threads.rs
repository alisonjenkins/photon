//! Threads: a message's replies open its thread in place of the room, where the composer
//! answers in the thread.

mod support;

use photon_client::ItemBody;
use iced::widget::text_editor::{Action, Edit};
use photon_iced::composer::ComposerMsg;
use photon_iced::shell::Message;
use photon_iced::timeline::CLOSE_THREAD;
use photon_iced::timeline::REPLY_IN_THREAD;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

/// A shell signed in with General open, where "plans?" has the reply "friday" in its thread.
fn opened_on_a_thread() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let mut root = message_from_bob("m1", "plans?");
    if let ItemBody::Event(event) = &mut root.body {
        event.thread_replies = 1;
    }
    let mut reply = message_from_bob("m2", "friday");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$m1".to_owned());
    }
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![root, message_from_bob("m3", "lunch"), reply],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn a_thread_opens_answers_and_closes() {
    let mut shell = opened_on_a_thread();
    assert!(shows(&shell, "lunch"), "the room is not shown");

    click(&mut shell, "1 reply");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, CLOSE_THREAD), "the thread did not open");
    assert!(shows(&shell, "plans?") && shows(&shell, "friday"));
    assert!(!shows(&shell, "lunch"), "the room shows under the thread");

    for c in "works for me".chars() {
        send(
            &mut shell,
            Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Insert(c)))),
        );
    }
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "works for me"),
        "the answer is not in the thread"
    );
    assert!(shows(&shell, CLOSE_THREAD), "sending left the thread");
    assert_eq!(shell.gui().composer_area().text(), "");

    click(&mut shell, CLOSE_THREAD);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, CLOSE_THREAD), "the thread stayed open");
    assert!(shows(&shell, "lunch"), "the room did not come back");
    assert!(
        shows(&shell, "2 replies"),
        "the root does not count the answer"
    );
}

#[test]
fn the_thread_keeps_its_own_draft() {
    let mut shell = opened_on_a_thread();
    send(
        &mut shell,
        Message::Composer(ComposerMsg::Edit(Action::Edit(Edit::Insert('r')))),
    );
    click(&mut shell, "1 reply");
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        shell.gui().composer_area().text(),
        "",
        "the room's draft followed"
    );
    click(&mut shell, CLOSE_THREAD);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        shell.gui().composer_area().text(),
        "r",
        "the room lost its draft"
    );
}

#[test]
fn a_message_with_no_replies_starts_a_thread_from_its_menu() {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "plans?")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "⋯");
    click(&mut shell, "⋯");
    click(&mut shell, REPLY_IN_THREAD);
    assert!(shows(&shell, CLOSE_THREAD), "the thread did not open");
    assert!(shows(&shell, "plans?"), "the message it starts from is gone");

    let typed = Action::Edit(Edit::Insert('k'));
    send(&mut shell, Message::Composer(ComposerMsg::Edit(typed)));
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    click(&mut shell, CLOSE_THREAD);
    assert!(shows(&shell, "1 reply"), "the reply did not start a thread");
}
