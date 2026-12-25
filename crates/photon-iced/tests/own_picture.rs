//! Changing one's own picture from one's own profile card (spec 021 A2), over the real core
//! and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::attach::{Attachments, Chosen, ChosenFile};
use photon_iced::shell::{Message, Shell};
use support::{click, client, send, shell, shows};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82";

#[allow(
    clippy::unnecessary_wraps,
    reason = "the file chooser answers with this type"
)]
fn file(bytes: &[u8]) -> Chosen {
    Ok(Some(ChosenFile {
        filename: "me.png".to_owned(),
        bytes: bytes.to_vec(),
    }))
}

/// My own card is open, and the file chooser answers `chosen`.
fn on_my_card(chosen: Chosen) -> (Shell<FakeCore>, FakeClient) {
    let client = client();
    let server = client.clone();
    let mut shell = shell(client).with_attachments(Attachments::new(
        || Box::pin(async { Ok(None) }),
        move || {
            let chosen = chosen.clone();
            Box::pin(async move { chosen })
        },
    ));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open_card(&mut shell, support::USER);
    (shell, server)
}

fn open_card(shell: &mut Shell<FakeCore>, user: &str) {
    send(shell, Message::OpenProfile(photon_api::UserId::new(user)));
}

#[test]
fn a_chosen_picture_becomes_mine_and_can_be_removed() {
    let (mut shell, _) = on_my_card(file(PNG));
    assert!(!shows(&shell, "Remove picture"), "there is none to remove");

    click(&mut shell, "Change picture");
    assert!(shows(&shell, "Remove picture"), "the picture was not saved");

    click(&mut shell, "Remove picture");
    assert!(
        !shows(&shell, "Remove picture"),
        "the picture is still there"
    );
    assert!(shows(&shell, "Change picture"));
}

#[test]
fn closing_the_chooser_changes_nothing() {
    let (mut shell, _) = on_my_card(Ok(None));
    click(&mut shell, "Change picture");
    assert!(shows(&shell, "Change picture"));
    assert!(!shows(&shell, "Remove picture"));
}

#[test]
fn a_file_that_is_no_picture_is_refused_in_words() {
    let (mut shell, _) = on_my_card(file(b"<svg/>"));
    click(&mut shell, "Change picture");
    assert!(shows(&shell, "Choose a PNG, JPEG, GIF or WebP picture."));
    assert!(!shows(&shell, "Remove picture"));

    click(&mut shell, "Close profile");
    open_card(&mut shell, support::USER);
    assert!(
        !shows(&shell, "Choose a PNG, JPEG, GIF or WebP picture."),
        "an old failure greets the next opening"
    );
}

#[test]
fn a_chooser_that_cannot_open_says_why() {
    let (mut shell, _) = on_my_card(Err("No file chooser".to_owned()));
    click(&mut shell, "Change picture");
    assert!(shows(&shell, "No file chooser"));
}

#[test]
fn a_refusal_says_so_and_can_be_tried_again() {
    let (mut shell, server) = on_my_card(file(PNG));
    server.fail_next(Operation::SaveProfile, "too large");
    click(&mut shell, "Change picture");
    assert!(!shows(&shell, "Remove picture"));
    assert!(
        !shows(&shell, "Saving your picture…"),
        "the save never ended"
    );

    click(&mut shell, "Change picture");
    assert!(shows(&shell, "Remove picture"));
}

#[test]
fn someone_elses_card_does_not_offer_to_change_their_picture() {
    let (mut shell, _) = on_my_card(file(PNG));
    open_card(&mut shell, "@bob:example.org");
    assert!(!shows(&shell, "Change picture"));
}
