//! The encryption panel over the real core and its in-memory back-end: verify a session with
//! emoji, set up key backup and see the key once, restore from a key (spec 017, T047).
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_api::verification_ended::CancelReason;
use photon_api::encryption::{
    EncryptionVm, RecoveryVm, VerificationCommand, VerificationSession, VerificationState,
    VerificationVm,
};
use photon_api::frontend::EncryptionView;
use photon_api::settings::Edit;
use photon_api::strings::MessageId;
use photon_api::strings::StringsApi;
use photon_core::FakeCore;
use photon_iced::encryption::{EncryptionArea, EncryptionMsg};
use photon_iced::identity_reset::START_OVER;
use photon_iced::key_check::KeyCheckArea;
use photon_iced::keys::KeysArea;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use support::keyboard::{Key, Keyboard};
use support::{click, client, send, shell, shows, sign_in};

fn area() -> EncryptionArea {
    EncryptionArea::new(FakeCore::text)
}

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";

const fn status(recovery: RecoveryStatus) -> EncryptionStatus {
    EncryptionStatus {
        recovery,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::Unknown,
    }
}

/// Open the panel as Settings → Account → Manage… does.
fn open_panel(shell: &mut photon_iced::shell::Shell<FakeCore>) {
    send(
        shell,
        Message::Settings(SettingsMsg::Edit {
            page: "account",
            row: "recovery",
            edit: Edit::Action("open-recovery"),
        }),
    );
}

fn type_key(shell: &mut photon_iced::shell::Shell<FakeCore>, key: &str) {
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

    assert!(shows(
        &shell,
        "The recovery key or passphrase is not valid."
    ));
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

    open_panel(&mut shell);
    click(&mut shell, "Set up key backup");

    let key = "EsTj fake 0000 1111 2222 3333 4444 5555 6666 7777 8888";
    assert!(shows(&shell, "Save your new recovery key"));
    assert!(shows(&shell, key), "the new key is not shown");
    click(&mut shell, "I have written the key down");
    assert!(!shows(&shell, key), "the key is still on screen");
    assert!(shows(&shell, "Your keys are backed up"));
}

#[test]
fn a_new_key_can_be_copied_until_it_is_written_down() {
    use photon_iced::encryption::{COPIED, NOT_COPIED};
    const NEW: &str = "EsTj fake 0000 1111 2222 3333 4444 5555 6666 7777 8888";
    let client = client();
    client.set_encryption_status(status(RecoveryStatus::Disabled));
    let mut shell = shell(client);
    sign_in(&mut shell);
    open_panel(&mut shell);
    click(&mut shell, "Set up key backup");

    assert!(shows(&shell, "Copy key"));
    send(&mut shell, Message::Encryption(EncryptionMsg::KeyCopied(false)));
    assert!(shows(&shell, NOT_COPIED));
    send(&mut shell, Message::Encryption(EncryptionMsg::KeyCopied(true)));
    assert!(shows(&shell, COPIED));
    assert!(shows(&shell, NEW), "the key went before it was kept");

    click(&mut shell, "I have written the key down");
    assert!(!shows(&shell, COPIED));
    assert!(!shows(&shell, "Copy key"));
}

#[test]
fn copying_hands_over_the_new_key_and_only_that() {
    use photon_iced::encryption::EncryptionRequest;
    use photon_api::encryption::RecoveryKey;
    let mut area = area();
    assert!(
        area.update(EncryptionMsg::CopyKey).is_none(),
        "copied with no new key on screen"
    );

    let new = photon_iced::shell::Handoff::new(Some(RecoveryKey::new(KEY.to_owned())));
    let _ = area.update(EncryptionMsg::SetUpFinished(new));
    let Some(EncryptionRequest::Copy(key)) = area.update(EncryptionMsg::CopyKey) else {
        panic!("nothing was copied");
    };
    assert_eq!(key.expose(), KEY);

    // Signed out: the key goes with the account.
    area.show_encryption(&EncryptionVm::default());
    assert!(area.update(EncryptionMsg::CopyKey).is_none());
}

#[test]
fn a_session_that_nothing_vouches_for_is_not_given_a_useless_key() {
    let client = client();
    client.set_encryption_status(status(RecoveryStatus::Disabled));
    client.set_session_verified(false);
    let mut shell = shell(client.clone());
    sign_in(&mut shell);

    open_panel(&mut shell);

    assert!(shows(&shell, FakeCore::text(MessageId::VerifyBeforeSetUp)));
    assert!(!shows(&shell, "Set up key backup"));
    click(&mut shell, START_OVER);
    assert!(shows(&shell, "Reset your identity?"));

    // Another session verified it: the key is offered as ever.
    click(&mut shell, "Cancel");
    client.set_session_verified(true);
    open_panel(&mut shell);
    assert!(shows(&shell, "Set up key backup"));
    assert!(!shows(&shell, START_OVER));
}

#[test]
fn a_session_already_verified_is_not_asked_to_verify_itself() {
    let client = client();
    client.set_session_verified(true);
    let mut shell = shell(client);
    sign_in(&mut shell);

    open_panel(&mut shell);

    assert!(shows(&shell, photon_iced::encryption::VERIFIED));
    assert!(shows(&shell, "Start verification"));
}

#[test]
fn opening_the_panel_reads_the_status_again() {
    let client = client();
    let mut shell = shell(client.clone());
    sign_in(&mut shell);
    client.set_encryption_status(status(RecoveryStatus::Disabled));

    open_panel(&mut shell);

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

    open_panel(&mut shell);
    click(&mut shell, "Start verification");

    assert!(shows(&shell, "Waiting for your other session to accept."));
}

fn incoming(state: VerificationState) -> EncryptionVm {
    EncryptionVm {
        status: None,
        session_verified: None,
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
        ..EncryptionVm::default()
    }
}

/// Presses Tab `count` times, then `key`, and returns what that last key sent.
fn after_tabs(area: &EncryptionArea, count: usize, key: Key) -> Vec<Message> {
    let mut keys = Keyboard::new();
    for _ in 0..count {
        let _ = keys.press(area.view(&KeysArea::default(), &KeyCheckArea::default()), Key::Tab);
    }
    keys.press(area.view(&KeysArea::default(), &KeyCheckArea::default()), key)
}

#[test]
fn every_verification_button_is_a_tab_stop_that_enter_or_space_presses() {
    let mut area = area();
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
    let mut area = area();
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
    let mut area = area();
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
    let mut area = area();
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
fn escape_closes_the_panel_before_the_settings_screen() {
    let mut shell = shell(client());
    sign_in(&mut shell);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    open_panel(&mut shell);
    assert!(shows(&shell, "Verification"));

    send(
        &mut shell,
        Message::Cards(photon_iced::cards::CardsMsg::Dismiss),
    );

    assert!(!shows(&shell, "Verification"), "the panel is still open");
    assert!(
        shows(&shell, "Close settings"),
        "the settings screen closed with it"
    );
}

#[test]
fn the_missing_keys_prompt_opens_the_panel_once_per_sign_in() {
    let missing = EncryptionVm {
        status: Some(status(RecoveryStatus::Incomplete)),
        ..EncryptionVm::default()
    };
    let mut area = area();
    area.show_encryption(&missing);
    let _ = area.update(EncryptionMsg::Toggle);
    area.show_encryption(&missing);
    assert!(
        !area.is_open(),
        "a closed panel reopened on the same sign-in"
    );

    area.show_encryption(&EncryptionVm::default());
    area.show_encryption(&missing);
    assert!(
        area.is_open(),
        "a new sign-in missing keys was not prompted"
    );
}

#[test]
fn only_a_request_someone_else_made_opens_the_panel() {
    let mut ours = incoming(VerificationState::Requested);
    if let Some(session) = ours.verification.session.as_mut() {
        session.we_started = true;
    }
    let mut area = area();
    area.show_encryption(&ours);
    assert!(!area.is_open(), "our own request opened a closed panel");

    area.show_encryption(&incoming(VerificationState::Ready {
        sas: true,
        qr_show: false,
        qr_scan: false,
    }));
    assert!(
        !area.is_open(),
        "a later step of their request opened the panel"
    );
}

#[test]
fn set_up_sends_a_passphrase_only_when_one_was_typed() {
    use photon_iced::encryption::EncryptionRequest;
    let mut area = area();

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
    let (lines, _) = photon_iced::encryption::verification_view(&vm, None);
    assert_eq!(lines, ["This session is verified."]);
}

#[test]
fn a_request_from_another_session_reads_as_a_sentence() {
    let mut vm = incoming(VerificationState::Requested);
    if let Some(session) = vm.verification.session.as_mut() {
        session.is_self = true;
    }
    let (lines, _) = photon_iced::encryption::verification_view(&vm, None);
    assert_eq!(lines, ["Your other session wants to verify with you."]);
}

#[test]
fn a_cancelled_verification_says_why_and_offers_another() {
    let (lines, actions) = photon_iced::encryption::verification_view(
        &incoming(VerificationState::Cancelled {
            reason: CancelReason::Mismatch,
            by_us: false,
        }),
        None,
    );
    let said: Vec<_> = lines.iter().map(String::as_str).collect();
    assert!(
        matches!(said.as_slice(), [why, next]
            if why.contains("did not match") && next.contains("Start again")),
        "{said:?}"
    );
    assert_eq!(actions, [photon_iced::encryption::VerificationAction::Start]);
}

fn ana() -> photon_api::encryption::DirectPerson {
    photon_api::encryption::DirectPerson {
        room_id: "!ana:example.org".to_owned(),
        name: "Ana".to_owned(),
    }
}

#[test]
fn an_open_direct_message_offers_its_person_first() {
    let (lines, actions) =
        photon_iced::encryption::verification_view(&EncryptionVm::default(), Some(&ana()));

    assert_eq!(
        lines.first().map(String::as_str),
        Some("Verify Ana to be sure who you are talking to.")
    );
    assert_eq!(
        actions,
        [
            photon_iced::encryption::VerificationAction::VerifyPerson,
            photon_iced::encryption::VerificationAction::Start
        ]
    );
}

#[test]
fn a_finished_flow_offers_the_person_again_without_the_invitation_line() {
    let (lines, actions) = photon_iced::encryption::verification_view(
        &incoming(VerificationState::Done),
        Some(&ana()),
    );

    assert_eq!(lines, ["@bob:example.org is verified."]);
    assert_eq!(
        actions.first(),
        Some(&photon_iced::encryption::VerificationAction::VerifyPerson)
    );
}

#[test]
fn a_request_to_a_person_waits_for_them_by_name() {
    let mut vm = EncryptionVm::default();
    vm.verification.starting = true;
    vm.verification.starting_room = Some("!ana:example.org".to_owned());
    let ana = ana();
    let view = |vm: &EncryptionVm, person| photon_iced::encryption::verification_view(vm, person).0;

    assert_eq!(view(&vm, Some(&ana)), ["Waiting for Ana to answer..."]);
    assert_eq!(view(&vm, None), ["Waiting for them to answer..."]);
    vm.verification.starting_room = None;
    assert_eq!(
        view(&vm, Some(&ana)),
        ["Waiting for your other sessions to answer..."]
    );
}

#[test]
fn verify_this_person_asks_the_core_for_them_and_nobody_without_a_dm() {
    use photon_iced::encryption::EncryptionRequest;
    let mut area = area();
    assert!(
        area.update(EncryptionMsg::VerifyPerson).is_none(),
        "asked to verify with no direct message open"
    );

    area.show_person(Some(ana()));
    let asked = area.update(EncryptionMsg::VerifyPerson);
    assert!(
        matches!(&asked, Some(EncryptionRequest::VerifyUser(person)) if *person == ana()),
        "{asked:?}"
    );
}

#[test]
fn opening_a_direct_message_lets_the_panel_verify_its_person() {
    // The fake reads its room list once, at sign-in: make the direct message first.
    let client = client();
    let room = tokio::runtime::Runtime::new()
        .expect("a tokio runtime")
        .block_on(async {
            client
                .sign_in_with_password(support::USER, support::SECRET)
                .await
                .expect("signed in");
            let room = client.start_dm("@bob:example.org").await;
            client.sign_out().await.expect("signed out");
            room
        })
        .expect("a direct message");
    let mut shell = shell(client);
    sign_in(&mut shell);
    send(
        &mut shell,
        Message::OpenRoom(photon_api::RoomId::new(room.as_str())),
    );
    open_panel(&mut shell);

    assert!(shows(
        &shell,
        "Verify @bob:example.org to be sure who you are talking to."
    ));
    click(&mut shell, "Verify this person");

    assert!(shows(&shell, "Waiting for @bob:example.org to accept."));
}
