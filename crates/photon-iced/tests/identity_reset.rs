//! The card that resets the account's identity, from the encryption panel to the new key.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::session::Password;
use photon_client::fake::ResetBy;
use photon_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_core::FakeCore;
use photon_iced::identity_reset::{CANCEL, CONTINUE, IdentityResetMsg, OPEN, RESET};
use photon_iced::shell::{Handoff, Message, Shell};
use support::{click, client, send, shell, shows, sign_in};

const NEW_KEY: &str = "EsTj reset 1111 2222 3333 4444 5555 6666 7777 8888";

/// Signed in on a session that lacks its keys, which opens the encryption panel by itself.
fn stuck(by: ResetBy) -> Shell<FakeCore> {
    let client = client().with_identity_reset(by);
    client.set_encryption_status(EncryptionStatus {
        recovery: RecoveryStatus::Incomplete,
        backup: BackupStatus::Disabled,
        older_history: OlderHistory::NeedsKey,
    });
    let mut shell = shell(client);
    sign_in(&mut shell);
    shell
}

fn password(shell: &mut Shell<FakeCore>, text: &str) {
    let typed = Handoff::new(Password::new(text.to_owned()));
    send(shell, Message::IdentityReset(IdentityResetMsg::Password(typed)));
}

#[test]
fn the_card_says_what_is_lost_and_cancel_goes_back() {
    let mut shell = stuck(ResetBy::Password);
    click(&mut shell, OPEN);
    assert!(shows(&shell, "Reset your identity?"));
    assert!(shows(
        &shell,
        "• Everyone who verified you has to verify you again."
    ));
    click(&mut shell, CANCEL);
    assert!(shows(&shell, OPEN), "the encryption panel is still there");
}

#[test]
fn the_password_leads_to_the_new_recovery_key() {
    let mut shell = stuck(ResetBy::Password);
    click(&mut shell, OPEN);
    click(&mut shell, RESET);
    assert!(shows(&shell, "Your server wants your password to allow this."));
    password(&mut shell, "wrong");
    click(&mut shell, CONTINUE);
    assert!(shows(&shell, "That password is wrong."));
    password(&mut shell, support::SECRET);
    click(&mut shell, CONTINUE);
    assert!(shows(&shell, NEW_KEY), "the new key is not shown");
    click(&mut shell, "I have written the key down");
    assert!(!shows(&shell, NEW_KEY));
    assert!(!shows(&shell, OPEN), "nothing is lost any more");
}

#[test]
fn a_typed_password_never_shows_in_a_debug_line() {
    let typed = Handoff::new(Password::new("hunter2".to_owned()));
    let message = Message::IdentityReset(IdentityResetMsg::Password(typed));
    assert!(!format!("{message:?}").contains("hunter2"));
}
