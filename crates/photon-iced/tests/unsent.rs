//! A message or file that could not be sent says why, and Retry and Delete work on it. One on
//! its way can be called off.

#![allow(clippy::expect_used)]

mod support;

use photon_api::timeline::NotSentReason;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::SendFailure;
use photon_client::SendState;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::unsent;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// The open room General with "hello" from Bob and "too long", which the homeserver refused.
fn with_an_unsent_message() -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello")],
    );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    client.leave_next_unsent(SendFailure::TooLarge);
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(client.send_message(GENERAL, "too long"))
        .expect("queued");
    // Opened again, as the room is after a restart.
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

fn why() -> String {
    format!("Not sent. {}", NotSentReason::TooLarge.why())
}

#[test]
fn an_unsent_message_says_why() {
    let (shell, _) = with_an_unsent_message();
    assert!(shows(&shell, "too long"));
    assert!(shows(&shell, &why()));
}

#[test]
fn retry_sends_it() {
    let (mut shell, _) = with_an_unsent_message();
    click(&mut shell, unsent::RETRY);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "too long"), "the message went");
    assert!(!shows(&shell, &why()), "it still says it was not sent");
}

#[test]
fn delete_drops_it() {
    let (mut shell, _) = with_an_unsent_message();
    click(&mut shell, unsent::DELETE);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "too long"));
    assert!(shows(&shell, "hello"), "another message went with it");
}

/// The open room General with "hello" from Bob and "wrong room", which is still on its way.
fn with_a_message_on_its_way() -> (Shell<FakeCore>, FakeClient) {
    let mut going = message_from_bob("m2", "wrong room");
    if let ItemBody::Event(event) = &mut going.body {
        event.event_ref = EventRef::LocalEcho {
            transaction_id: "t1".to_owned(),
        };
        event.send_state = Some(SendState::Sending);
    }
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello"), going],
    );
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    (shell, client)
}

#[test]
fn a_message_on_its_way_can_be_called_off() {
    let (mut shell, _) = with_a_message_on_its_way();
    assert!(shows(&shell, "sending"));
    click(&mut shell, unsent::CANCEL);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "wrong room"));
    assert!(shows(&shell, "hello"), "another message went with it");
}

#[test]
fn calling_off_a_message_that_has_just_gone_says_so() {
    let (mut shell, client) = with_a_message_on_its_way();
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(client.retry_send(GENERAL, "t1"))
        .expect("sent");
    click(&mut shell, unsent::CANCEL);
    assert!(shows(&shell, "The message has already been sent."));
}
