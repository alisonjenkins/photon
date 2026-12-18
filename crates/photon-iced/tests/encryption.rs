//! The encryption panel over the real core and its in-memory back-end: verify a session with
//! emoji, set up key backup and see the key once, restore from a key (spec 017, T047).
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use elementium_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_api::encryption::{
    EncryptionVm, RecoveryVm, VerificationCommand, VerificationSession, VerificationState,
    VerificationVm,
};
use photon_api::frontend::EncryptionView;
use photon_iced::encryption::{EncryptionArea, EncryptionMsg};
use photon_iced::shell::Message;
use support::keyboard::{Key, Keyboard};
use support::{click, client, send, shell, shows, sign_in};

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";

const fn status(recovery: RecoveryStatus) -> EncryptionStatus {
    EncryptionStatus {
        recovery,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::Unknown,
    }
}

fn type_key(shell: &mut photon_iced::shell::Shell<photon_core::FakeCore>, key: &str) {
    send(
        shell,
        Message::Encryption(EncryptionMsg::KeyTyped(key.to_owned())),
    );
}

#[test]
fn a_device_missing_its_keys_opens_the_panel_and_the_key_restores_them() {
    let client = client().with_recovery_key(KEY);
    client.set_encryption_status(status(RecoveryStatus::Incomplete));
    let mut shell = shell(client);
    sign_in(&mut shell);

    assert!(
        shows(&shell, "Unlock your message history"),
        "the panel did not open for the missing keys"
    );
    type_key(&mut shell, KEY);
    click(&mut shell, "Restore from recovery key");

    assert!(shows(&shell, "Keys restored."));
    assert!(shows(&shell, "Your keys are backed up"));
}

#[test]
fn a_wrong_key_says_why_and_restores_nothing() {
    let client = client().with_recovery_key(KEY);
    client.set_encryption_status(status(RecoveryStatus::Incomplete));
    let mut shell = shell(client);
    sign_in(&mut shell);

    type_key(&mut shell, "not the key");
    click(&mut shell, "Restore from recovery key");

    assert!(shows(&shell, "The recovery key or passphrase is not valid."));
    assert!(!shows(&shell, "Keys restored."));
}

#[test]
fn setting_up_shows_the_new_key_once() {
    let client = client();
    client.set_encryption_status(status(RecoveryStatus::Disabled));
    let mut shell = shell(client);
    sign_in(&mut shell);
    assert!(
        !shows(&shell, "Protect your message history"),
        "the panel opened with nothing missing"
    );

    click(&mut shell, "Encryption");
    click(&mut shell, "Set up key backup");

    let key = "EsTj fake 0000 1111 2222 3333 4444 5555 6666 7777 8888";
    assert!(shows(&shell, "Save your new recovery key"));
    assert!(shows(&shell, key), "the new key is not shown");
    click(&mut shell, "I have written the key down");
    assert!(!shows(&shell, key), "the key is still on screen");
    assert!(shows(&shell, "Your keys are backed up"));
}

#[test]
fn opening_the_panel_reads_the_status_again() {
    let client = client();
    let mut shell = shell(client.clone());
    sign_in(&mut shell);
    client.set_encryption_status(status(RecoveryStatus::Disabled));

    click(&mut shell, "Encryption");

    assert!(shows(&shell, "Recovery key: not set up."));
}

#[test]
fn a_request_from_another_person_opens_the_panel_and_runs_to_verified() {
    let client = client();
    let mut shell = shell(client.clone());
    sign_in(&mut shell);

    client.receive_verification_request("@bob:example.org");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "@bob:example.org wants to verify with you."));
    click(&mut shell, "Accept");
    assert!(shows(
        &shell,
        "Both sides are ready. Compare emoji with @bob:example.org."
    ));
    click(&mut shell, "Compare emoji");
    assert!(shows(
        &shell,
        "Check that @bob:example.org shows the same seven emoji, in this order."
    ));
    click(&mut shell, "They match");
    assert!(shows(&shell, "@bob:example.org is verified."));
}

#[test]
fn starting_verification_waits_for_the_other_session() {
    let mut shell = shell(client());
    sign_in(&mut shell);

    click(&mut shell, "Encryption");
    click(&mut shell, "Start verification");

    assert!(shows(&shell, "Waiting for your other session to accept."));
}

fn incoming(state: VerificationState) -> EncryptionVm {
    EncryptionVm {
        status: None,
        verification: VerificationVm {
            session: Some(VerificationSession {
                other_user_id: "@bob:example.org".to_owned(),
                we_started: false,
                is_self: false,
                state,
            }),
            ..VerificationVm::default()
        },
        recovery: RecoveryVm::default(),
    }
}

/// Presses Tab `count` times, then `key`, and returns what that last key sent.
fn after_tabs(area: &EncryptionArea, count: usize, key: Key) -> Vec<Message> {
    let mut keys = Keyboard::new();
    for _ in 0..count {
        let _ = keys.press(area.view(), Key::Tab);
    }
    keys.press(area.view(), key)
}

#[test]
fn a_closed_panel_is_one_button_tab_reaches() {
    assert_eq!(
        after_tabs(&EncryptionArea::default(), 1, Key::Enter),
        vec![Message::Encryption(EncryptionMsg::Toggle)]
    );
}

#[test]
fn every_verification_button_is_a_tab_stop_that_enter_or_space_presses() {
    let mut area = EncryptionArea::default();
    area.show_encryption(&incoming(VerificationState::Requested));
    assert!(area.is_open(), "an incoming request did not open the panel");

    assert_eq!(
        after_tabs(&area, 1, Key::Space),
        vec![Message::Encryption(EncryptionMsg::Toggle)],
        "the first stop is not Close"
    );
    assert_eq!(
        after_tabs(&area, 2, Key::Enter),
        vec![Message::Encryption(EncryptionMsg::Step(
            VerificationCommand::Accept
        ))]
    );
    assert_eq!(
        after_tabs(&area, 3, Key::Space),
        vec![Message::Encryption(EncryptionMsg::Step(
            VerificationCommand::Cancel
        ))]
    );
}

#[test]
fn the_emoji_buttons_never_put_a_match_first() {
    let mut area = EncryptionArea::default();
    let emoji = (0..7)
        .map(|n| ("🐶".to_owned(), format!("Dog {n}")))
        .collect();
    area.show_encryption(&incoming(VerificationState::Requested));
    area.show_encryption(&incoming(VerificationState::ShowingEmoji(emoji)));

    assert_eq!(
        after_tabs(&area, 2, Key::Enter),
        vec![Message::Encryption(EncryptionMsg::Step(
            VerificationCommand::Mismatch
        ))]
    );
    assert_eq!(
        after_tabs(&area, 3, Key::Enter),
        vec![Message::Encryption(EncryptionMsg::Step(
            VerificationCommand::Confirm
        ))]
    );
}

#[test]
fn the_restore_button_is_reached_after_the_key_field() {
    let mut area = EncryptionArea::default();
    area.show_encryption(&EncryptionVm {
        status: Some(status(RecoveryStatus::Incomplete)),
        ..EncryptionVm::default()
    });

    // Close, Start verification, the key field, then Restore.
    assert_eq!(
        after_tabs(&area, 4, Key::Enter),
        vec![Message::Encryption(EncryptionMsg::Restore)]
    );
}

#[test]
fn closing_the_panel_forgets_what_was_typed() {
    let mut area = EncryptionArea::default();
    let _ = area.update(EncryptionMsg::Toggle);
    let _ = area.update(EncryptionMsg::KeyTyped("half a key".to_owned()));
    let _ = area.update(EncryptionMsg::Toggle);
    let _ = area.update(EncryptionMsg::Toggle);

    let Some(photon_iced::encryption::EncryptionRequest::Restore(key)) =
        area.update(EncryptionMsg::Restore)
    else {
        panic!("restore asked the core for nothing");
    };
    assert!(key.is_empty(), "the typed text outlived the panel");
}

#[test]
fn the_missing_keys_prompt_opens_the_panel_once_per_sign_in() {
    let missing = EncryptionVm {
        status: Some(status(RecoveryStatus::Incomplete)),
        ..EncryptionVm::default()
    };
    let mut area = EncryptionArea::default();
    area.show_encryption(&missing);
    let _ = area.update(EncryptionMsg::Toggle);
    area.show_encryption(&missing);
    assert!(!area.is_open(), "a closed panel reopened on the same sign-in");

    area.show_encryption(&EncryptionVm::default());
    area.show_encryption(&missing);
    assert!(area.is_open(), "a new sign-in missing keys was not prompted");
}

#[test]
fn only_a_request_someone_else_made_opens_the_panel() {
    let mut ours = incoming(VerificationState::Requested);
    if let Some(session) = ours.verification.session.as_mut() {
        session.we_started = true;
    }
    let mut area = EncryptionArea::default();
    area.show_encryption(&ours);
    assert!(!area.is_open(), "our own request opened a closed panel");

    area.show_encryption(&incoming(VerificationState::Ready {
        sas: true,
        qr_show: false,
        qr_scan: false,
    }));
    assert!(!area.is_open(), "a later step of their request opened the panel");
}

#[test]
fn set_up_sends_a_passphrase_only_when_one_was_typed() {
    use photon_iced::encryption::EncryptionRequest;
    let mut area = EncryptionArea::default();

    let blank = area.update(EncryptionMsg::SetUp);
    assert!(
        matches!(blank, Some(EncryptionRequest::SetUp(None))),
        "an empty field became a passphrase: {blank:?}"
    );

    let _ = area.update(EncryptionMsg::KeyTyped("hunter2 hunter2".to_owned()));
    let typed = area.update(EncryptionMsg::SetUp);
    let Some(EncryptionRequest::SetUp(Some(passphrase))) = typed else {
        panic!("the typed passphrase was dropped: {typed:?}");
    };
    assert_eq!(passphrase.expose(), "hunter2 hunter2");
}

#[test]
fn a_verified_session_is_named_as_this_one() {
    let mut vm = incoming(VerificationState::Done);
    if let Some(session) = vm.verification.session.as_mut() {
        session.is_self = true;
    }
    let (lines, _) = photon_iced::encryption::verification_view(&vm);
    assert_eq!(lines, ["This session is verified."]);
}

#[test]
fn every_word_the_panel_uses_has_text() {
    use photon_api::strings::MessageId as Id;
    use photon_iced::encryption::say;
    for id in [
        Id::SetUpBackup,
        Id::RestoreFromKey,
        Id::KeyWrittenDown,
        Id::Close,
        Id::SaveNewKeyHeadline,
        Id::SettingUpHeadline,
        Id::RestoringHeadline,
        Id::CheckingHeadline,
        Id::RecoveryKeyHeadline,
        Id::ProtectHistoryHeadline,
        Id::UnlockHistoryHeadline,
        Id::BackedUpHeadline,
        Id::RecoveryChecking,
        Id::RecoveryNotSetUp,
        Id::RecoveryIncomplete,
        Id::RecoveryEnabled,
        Id::BackupOff,
        Id::BackupOn,
        Id::BackupDownloading,
        Id::OlderChecking,
        Id::OlderReadable,
        Id::OlderNeedKey,
        Id::OlderUnavailable,
        Id::CheckingStatus,
        Id::SettingUpBackup,
        Id::RestoringKeys,
        Id::KeysRestored,
        Id::NewKeyBelow,
        Id::KeyOrPassphrase,
        Id::PassphraseOptional,
    ] {
        assert!(!say(id).is_empty(), "{id:?} has no text");
    }
}
