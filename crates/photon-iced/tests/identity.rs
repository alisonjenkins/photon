//! The line that says whose identity changed (parity row A4), over the real core and its
//! in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_client::ChangedIdentity;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::identity::ACCEPT;
use photon_iced::identity::VERIFY;
use photon_iced::identity::WITHDRAW;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const BOB: &str = "Bob's identity has changed.";
const CAROL: &str = "Carol's identity has changed since you verified them. Messages to them wait \
                     until you verify them again or withdraw that.";

/// General open, with the new identities of `people`: their names, and whether they had been
/// verified.
fn changed(people: &[(&str, bool)]) -> (Shell<FakeCore>, FakeClient) {
    let client = client()
        .with_room(room(GENERAL, "General"), vec![])
        .with_room(room(RANDOM, "Random"), vec![]);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    let people = people
        .iter()
        .map(|(name, was_verified)| ChangedIdentity {
            user_id: format!("@{}:example.org", name.to_lowercase()),
            name: (*name).to_owned(),
            was_verified: *was_verified,
        })
        .collect();
    client.set_changed_identities(GENERAL, people);
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

#[test]
fn the_room_says_whose_identity_changed_until_that_is_accepted() {
    let (mut shell, _) = changed(&[("Bob", false)]);
    assert!(shows(&shell, BOB));
    click(&mut shell, ACCEPT);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, BOB), "the line stayed");
}

#[test]
fn someone_verified_comes_first_and_the_next_one_follows() {
    let (mut shell, _) = changed(&[("Bob", false), ("Carol", true)]);
    assert!(shows(
        &shell,
        &format!("{CAROL} One other person's has changed too.")
    ));
    click(&mut shell, WITHDRAW);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, BOB));
}

#[test]
fn verifying_opens_the_flow() {
    let (mut shell, _) = changed(&[("Carol", true)]);
    click(&mut shell, VERIFY);
    send(&mut shell, Message::CoreChanged);
    let vm = photon_api::encryption::EncryptionApi::encryption(shell.core().as_ref()).snapshot();
    let session = vm.verification.session.as_ref();
    assert_eq!(
        session.map(|session| session.other_user_id.as_str()),
        Some("@carol:example.org")
    );
}

#[test]
fn a_refused_accept_says_so() {
    let (mut shell, client) = changed(&[("Bob", false)]);
    client.fail_next(Operation::AcceptIdentity, "store closed");
    click(&mut shell, ACCEPT);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, BOB));
    assert!(shows(
        &shell,
        "Accepting the new identity failed. The log has details."
    ));
}

#[test]
fn another_room_does_not_show_it() {
    let (mut shell, _) = changed(&[("Bob", false)]);
    send(&mut shell, Message::OpenRoom(RoomId::new(RANDOM)));
    assert!(!shows(&shell, BOB));
}
