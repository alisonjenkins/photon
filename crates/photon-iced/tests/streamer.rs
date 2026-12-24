//! Streamer mode keeps a new recovery key off the screen.
#![allow(clippy::expect_used)]

mod support;

use photon_api::encryption::RecoveryKey;
use photon_api::settings::{Edit, SettingsApi};
use photon_api::streamer::HIDDEN;
use photon_core::FakeCore;
use photon_iced::encryption::EncryptionMsg;
use photon_iced::shell::{Handoff, Message, Shell};
use support::{client, send, shell, shows};

const KEY: &str = "EsTc 1234 5678";

fn turn(shell: &mut Shell<FakeCore>, when: usize) {
    let core = shell.core();
    core.edit_setting("streamer", "when", Edit::Choose(when))
        .expect("it is taken");
    send(shell, Message::CoreChanged);
}

#[test]
fn a_new_recovery_key_is_shown_only_without_streamer_mode() {
    let mut shell = shell(client());
    support::sign_in(&mut shell);
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    let key = Handoff::new(Some(RecoveryKey::new(KEY.to_owned())));
    let made = EncryptionMsg::SetUpFinished(key);
    send(&mut shell, Message::Encryption(made));
    assert!(shows(&shell, KEY));

    turn(&mut shell, 2);
    assert!(!shows(&shell, KEY), "the key is on the stream");
    assert!(shows(&shell, HIDDEN));

    turn(&mut shell, 0);
    assert!(shows(&shell, KEY));
}
