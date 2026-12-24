//! Changing the recovery key and exporting the room keys from the encryption panel.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::encryption::RecoveryKey;
use photon_api::settings::Edit;
use photon_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_core::FakeCore;
use photon_iced::encryption::EncryptionMsg;
use photon_iced::attach::Attachments;
use photon_iced::keys::{ASK_CHANGE, ASK_EXPORT, CANCEL, CHANGE, EXPORT, KeysMsg};
use photon_iced::keys::{ASK_IMPORT, IMPORT};
use photon_iced::keys::{ALL_ROOMS, only_label};
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{Handoff, Message, Shell};
use support::{click, client, room, send, shell, shows, sign_in};

const NEW_KEY: &str = "EsTj changed 1111 2222 3333 4444 5555 6666 7777 8888";

/// A signed-in shell with the encryption panel open and recovery in state `recovery`.
fn panel(recovery: RecoveryStatus) -> Shell<FakeCore> {
    let client = client();
    client.set_encryption_status(EncryptionStatus {
        recovery,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::Unknown,
    });
    let mut shell = shell(client);
    sign_in(&mut shell);
    send(
        &mut shell,
        Message::Settings(SettingsMsg::Edit {
            page: "account",
            row: "recovery",
            edit: Edit::Action("open-recovery"),
        }),
    );
    shell
}

fn typed(text: &str) -> Handoff<RecoveryKey> {
    Handoff::new(RecoveryKey::new(text.to_owned()))
}

#[test]
fn changing_the_key_asks_first_and_shows_the_new_one_once() {
    let mut shell = panel(RecoveryStatus::Enabled);
    click(&mut shell, ASK_CHANGE);
    assert!(shows(&shell, "You get a new recovery key to write down, and the old one stops working. Your sessions stay signed in."));
    assert!(!shows(&shell, NEW_KEY));

    click(&mut shell, CHANGE);
    assert!(shows(&shell, NEW_KEY), "the new key is not shown");
    assert!(!shows(&shell, ASK_EXPORT), "nothing else is offered yet");
    click(&mut shell, "I have written the key down");
    assert!(!shows(&shell, NEW_KEY));
    assert!(shows(&shell, ASK_CHANGE));
}

#[test]
fn a_new_key_opens_the_panel_again_if_it_was_closed() {
    let mut shell = panel(RecoveryStatus::Enabled);
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    let key = Handoff::new(Some(RecoveryKey::new(NEW_KEY.to_owned())));
    send(&mut shell, Message::Keys(KeysMsg::ChangeEnded(key)));
    assert!(shows(&shell, NEW_KEY));
}

#[test]
fn without_a_recovery_key_only_the_export_is_offered() {
    let shell = panel(RecoveryStatus::Disabled);
    assert!(!shows(&shell, ASK_CHANGE));
    assert!(shows(&shell, ASK_EXPORT));
}

#[test]
fn the_export_wants_the_same_passphrase_twice() {
    let mut shell = panel(RecoveryStatus::Enabled);
    let folder = tempfile::tempdir().expect("temp dir");
    shell
        .core()
        .use_downloads(Some(folder.path().to_owned()), Arc::new(|_| Ok(())));
    click(&mut shell, ASK_EXPORT);
    send(&mut shell, Message::Keys(KeysMsg::Passphrase(typed("one"))));
    send(&mut shell, Message::Keys(KeysMsg::Again(typed("two"))));
    click(&mut shell, EXPORT);
    assert!(shows(&shell, "The two passphrases are not the same."));

    send(&mut shell, Message::Keys(KeysMsg::Again(typed("one"))));
    click(&mut shell, EXPORT);
    assert!(shows(
        &shell,
        "Saved photon-room-keys.txt to Downloads. Keep its passphrase safe."
    ));
    assert!(folder.path().join("photon-room-keys.txt").exists());
    assert!(shows(&shell, ASK_EXPORT), "the form is still open");
}

#[test]
fn cancel_closes_the_form() {
    let mut shell = panel(RecoveryStatus::Enabled);
    click(&mut shell, ASK_EXPORT);
    click(&mut shell, CANCEL);
    assert!(!shows(&shell, EXPORT));
    assert!(shows(&shell, ASK_EXPORT));
}

#[test]
fn what_is_typed_never_shows_in_a_debug_line() {
    let message = Message::Keys(KeysMsg::Passphrase(typed("hunter2")));
    assert!(!format!("{message:?}").contains("hunter2"));
}

#[test]
fn a_chosen_file_is_imported_with_its_passphrase() {
    let folder = tempfile::tempdir().expect("temp dir");
    let file = folder.path().join("element-keys.txt");
    std::fs::write(&file, "-----BEGIN MEGOLM SESSION DATA-----\n").expect("written");
    let attachments = Attachments::new(
        || Box::pin(std::future::ready(Ok(None))),
        || Box::pin(std::future::ready(Ok(None))),
    )
    .with_files(
        move || Box::pin(std::future::ready(Ok(vec![file.clone()]))),
        || Box::pin(std::future::ready(Ok(Vec::new()))),
    );
    let mut shell = panel(RecoveryStatus::Disabled).with_attachments(attachments);
    click(&mut shell, ASK_IMPORT);
    assert!(shows(&shell, "File: element-keys.txt"));

    send(
        &mut shell,
        Message::Keys(KeysMsg::Passphrase(typed("wrong"))),
    );
    click(&mut shell, IMPORT);
    assert!(shows(&shell, "That passphrase does not open the file."));
    assert!(shows(&shell, "File: element-keys.txt"), "the form closed");

    send(
        &mut shell,
        Message::Keys(KeysMsg::Passphrase(typed("pass"))),
    );
    click(&mut shell, IMPORT);
    assert!(shows(
        &shell,
        "Imported 1 of 1 room keys. The messages they open appear soon."
    ));
    assert!(shows(&shell, ASK_IMPORT), "the form is still open");
}

#[test]
fn a_closed_file_chooser_changes_nothing() {
    let mut shell = panel(RecoveryStatus::Disabled);
    let closed = Message::Keys(KeysMsg::ImportChosen(Ok(Vec::new())));
    send(&mut shell, closed);
    assert!(!shows(&shell, IMPORT));
    assert!(shows(&shell, ASK_IMPORT));
}

#[test]
fn the_export_can_be_of_the_open_room_alone() {
    let mut shell = shell(client().with_room(room("!g:example.org", "General"), Vec::new()));
    sign_in(&mut shell);
    let only = only_label("General");
    let panel = Message::Encryption(EncryptionMsg::Toggle);
    send(&mut shell, panel.clone());
    click(&mut shell, ASK_EXPORT);
    assert!(!shows(&shell, &only), "no room is open");
    send(&mut shell, panel.clone());

    send(&mut shell, Message::OpenRoom(RoomId::new("!g:example.org")));
    send(&mut shell, panel);
    click(&mut shell, ASK_EXPORT);
    click(&mut shell, &only);
    let line = "Saves the keys to the encrypted messages in “General” in a file that Element and other Matrix apps can import. Anyone with the file and its passphrase can read those messages.";
    assert!(shows(&shell, line));
    click(&mut shell, ALL_ROOMS);
    assert!(!shows(&shell, line));
    assert!(shows(&shell, &only));
}
