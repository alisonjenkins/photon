//! Constitution II for `EncryptionApi`: each method runs in its own span, and no recovery key
//! or passphrase reaches a span, an event or a `Debug` print.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use elementium_client::fake::FakeClient;
use elementium_observability_test::LogCapture;
use photon_api::encryption::{EncryptionApi, RecoveryKey, VerificationCommand, VerifyWith};
use support::{block_on, signed_in_core};

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";
const PASSPHRASE: &str = "a passphrase nobody may read";
const WRONG: &str = "a wrong key nobody may read";

#[test]
fn every_method_runs_in_its_own_span_and_none_shows_a_key() {
    assert!(!format!("{:?}", RecoveryKey::new(KEY.to_owned())).contains(KEY));

    let capture = LogCapture::new();
    capture.install_global();
    let client = FakeClient::new()
        .with_account(support::USER, support::PASSWORD)
        .with_recovery_key(KEY);
    let (core, token) = signed_in_core(&client);

    block_on(core.refresh_encryption(&token));
    core.poll_encryption(&token);
    block_on(core.start_verification(&token, VerifyWith::OwnSessions));
    core.poll_encryption(&token);
    block_on(core.verification_step(&token, VerificationCommand::Cancel));
    let refused = block_on(core.restore_recovery(&token, RecoveryKey::new(WRONG.to_owned())));
    assert!(refused.is_err());
    let made = block_on(core.setup_recovery(&token, Some(RecoveryKey::new(PASSPHRASE.to_owned()))))
        .expect("recovery is set up");
    let new_key = made.expose().to_owned();
    block_on(core.restore_recovery(&token, made)).expect("the new key restores");
    core.forget_encryption();

    for name in [
        "encryption.refresh",
        "encryption.poll",
        "encryption.start_verification",
        "encryption.verification_step",
        "encryption.restore_recovery",
        "encryption.setup_recovery",
        "encryption.forget",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
    for secret in [KEY, PASSPHRASE, WRONG, new_key.as_str()] {
        for event in capture.events() {
            assert!(!format!("{event:?}").contains(secret), "{event:?}");
        }
        for span in capture.spans() {
            assert!(!format!("{span:?}").contains(secret), "{span:?}");
        }
    }
}
