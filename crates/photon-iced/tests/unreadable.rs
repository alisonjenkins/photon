//! Messages that will not decrypt, in the iced timeline: why, and the button that may help.
#![allow(clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::unreadable::KeyAnswer;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::UtdReason;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_core::unreadable::words;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::unreadable::ASK;
use photon_iced::unreadable::OPEN;
use support::click;
use support::send;
use support::shows;

const ROOM: &str = "!general:example.org";

/// The room open with one message in it that will not decrypt, for `reason`.
fn locked(client: FakeClient, reason: UtdReason) -> (Shell<FakeCore>, FakePort) {
    let mut item = support::message_from_bob("locked", "ciphertext");
    if let ItemBody::Event(event) = &mut item.body {
        event.decryption = Decryption::UnableToDecrypt { reason };
    }
    let (mut shell, port) = support::shell_with_port(client.with_room(support::room(ROOM, "General"), vec![item]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(ROOM)));
    send(&mut shell, Message::CoreChanged);
    drop(port.take_requests());
    (shell, port)
}

#[test]
fn a_missing_key_is_asked_for_again() {
    let (mut shell, port) = locked(support::client(), UtdReason::MissingKey);
    assert!(shows(&shell, words(UtdReason::MissingKey)));
    click(&mut shell, ASK);
    assert_eq!(port.take_requests(), ["ask_for_key"]);
    let Some(asked) = KeyAnswer::Asked.message() else {
        panic!("it says who was asked");
    };
    assert!(shows(&shell, asked));
}

#[test]
fn a_key_from_the_backup_needs_no_words() {
    let client = support::client().with_keys_in_backup();
    let (mut shell, _) = locked(client, UtdReason::MissingKey);
    click(&mut shell, ASK);
    assert!(!shows(
        &shell,
        KeyAnswer::Asked.message().unwrap_or_default()
    ));
}

#[test]
fn a_session_that_is_not_verified_is_sent_to_the_encryption_panel() {
    let (mut shell, _) = locked(support::client(), UtdReason::HistoricalUnverifiedDevice);
    assert!(!shows(&shell, ASK));
    click(&mut shell, OPEN);
    assert!(shows(&shell, "Verification"));
}

#[test]
fn a_message_that_nothing_opens_has_no_button() {
    let (shell, _) = locked(support::client(), UtdReason::SentBeforeJoined);
    assert!(shows(&shell, words(UtdReason::SentBeforeJoined)));
    assert!(!shows(&shell, ASK) && !shows(&shell, OPEN));
}
