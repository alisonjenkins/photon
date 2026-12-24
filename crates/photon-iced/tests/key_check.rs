//! Checking the recovery key in the iced window, and the line that asks for it (row A3).
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::encryption::RecoveryKey;
use photon_client::BackupStatus;
use photon_client::EncryptionStatus;
use photon_client::OlderHistory;
use photon_client::RecoveryStatus;
use photon_core::FakeCore;
use photon_iced::encryption::EncryptionMsg;
use photon_iced::key_check::ASK;
use photon_iced::key_check::CHECK;
use photon_iced::key_check::FIND;
use photon_iced::key_check::KeyCheckMsg;
use photon_iced::key_check::LATER;
use photon_iced::key_check::NEVER;
use photon_iced::key_check::NOT_NOW;
use photon_iced::key_check::QUESTION;
use photon_iced::shell::Handoff;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::send;
use support::shell_core_port;
use support::shows;
use support::sign_in;

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";

/// A signed-in shell whose session holds its keys, and its core.
fn signed_in() -> (Shell<FakeCore>, Arc<FakeCore>) {
    let client = client().with_recovery_key(KEY);
    client.set_encryption_status(EncryptionStatus {
        recovery: RecoveryStatus::Enabled,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::Available,
    });
    let (mut shell, core, _) = shell_core_port(client);
    sign_in(&mut shell);
    (shell, core)
}

fn type_key(shell: &mut Shell<FakeCore>, text: &str) {
    let typed = Handoff::new(RecoveryKey::new(text.to_owned()));
    send(shell, Message::KeyCheck(KeyCheckMsg::Typed(typed)));
}

#[test]
fn a_wrong_key_stays_to_correct_and_the_right_one_closes_the_form() {
    let (mut shell, _) = signed_in();
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    click(&mut shell, ASK);
    type_key(&mut shell, "EsTj 9999");
    click(&mut shell, CHECK);
    assert!(shows(&shell, "That is not your recovery key. If you no longer have it, change it to get a new one."));
    assert!(shows(&shell, CHECK), "the form closed");

    type_key(&mut shell, KEY);
    click(&mut shell, CHECK);
    assert!(shows(&shell, "That is your recovery key. Keep it where it is."));
    assert!(shows(&shell, ASK));
}

#[test]
fn a_new_key_is_checked_once_it_is_written_down() {
    let (mut shell, _) = signed_in();
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    click(&mut shell, photon_iced::keys::ASK_CHANGE);
    click(&mut shell, photon_iced::keys::CHANGE);
    assert!(!shows(&shell, CHECK), "asked while the key is still shown");
    click(&mut shell, "I have written the key down");
    assert!(shows(&shell, CHECK));
    click(&mut shell, NOT_NOW);
    assert!(shows(&shell, ASK));
}

/// 200 days after the clock the shell starts with.
const fn much_later() -> u64 {
    1_782_909_296_000 + 200 * 24 * 60 * 60 * 1000
}

#[test]
fn the_line_asks_after_a_while_and_opens_the_form() {
    let (mut shell, core) = signed_in();
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, QUESTION));
    core.set_wall_clock(much_later);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, QUESTION));

    click(&mut shell, FIND);
    assert!(shows(&shell, CHECK));
    click(&mut shell, NOT_NOW);
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    assert!(shows(&shell, QUESTION), "looking is no answer");
    click(&mut shell, LATER);
    assert!(!shows(&shell, QUESTION));
}

#[test]
fn the_line_can_be_sent_away_for_good() {
    let (mut shell, core) = signed_in();
    core.set_wall_clock(much_later);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, NEVER);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, QUESTION));
}
