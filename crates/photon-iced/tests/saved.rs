//! Saving a message for later from its menu, and going back to it from the list.

mod support;

use std::sync::Arc;

use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::saved::REMOVE;
use photon_iced::saved::SAVE;
use photon_iced::saved::SAVED_MESSAGES;
use photon_iced::saved::UNSAVE;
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

fn opened() -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(
            room("!general:example.org", "General"),
            vec![message_from_bob("m1", "the plan for Friday")],
        )
        .with_room(
            room("!random:example.org", "Random"),
            vec![message_from_bob("r1", "in random")],
        );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

fn menu(shell: &mut Shell<FakeCore>) {
    let open = TimelineMsg::ToggleMenu(Arc::from("m1"));
    send(shell, Message::Timeline(open));
}

#[test]
fn a_saved_message_is_listed_from_another_room_and_opens_where_it_was_said() {
    let (mut shell, _) = opened();
    menu(&mut shell);
    click(&mut shell, SAVE);
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "the plan for Friday"));

    click(&mut shell, SAVED_MESSAGES);
    assert!(shows(&shell, "Bob in General"));
    click(&mut shell, "the plan for Friday");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, REMOVE), "the list stayed open");
    menu(&mut shell);
    click(&mut shell, UNSAVE);
    click(&mut shell, SAVED_MESSAGES);
    assert!(shows(&shell, "Nothing is saved. A message's menu has Save for later."));
}

#[test]
fn a_message_is_taken_off_the_open_list_and_a_refusal_is_said() {
    let (mut shell, client) = opened();
    client.fail_next(Operation::SetSaved, "server down");
    menu(&mut shell);
    click(&mut shell, SAVE);
    assert!(shows(&shell, "Your saved messages could not be changed."));
    menu(&mut shell);
    click(&mut shell, SAVE);
    assert!(!shows(&shell, "Your saved messages could not be changed."));
    click(&mut shell, SAVED_MESSAGES);
    click(&mut shell, REMOVE);
    assert!(!shows(&shell, "Bob in General"));
}
