//! Checking the recovery key through `KeyCheckApi`, and being reminded to.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::encryption::EncryptionApi;
use photon_api::encryption::RecoveryKey;
use photon_api::key_check::KeyCheckApi;
use photon_api::key_check::KeyCheckResult;
use photon_api::key_check::KeyCheckVm;
use photon_api::key_check::PutOff;
use photon_api::keys::KeysApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::signed_in_core;

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";

fn key(text: &str) -> RecoveryKey {
    RecoveryKey::new(text.to_owned())
}

/// A core whose session holds its keys.
fn restored(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.restore_recovery(&session, key(KEY))).expect("restored");
    (core, session)
}

fn client() -> FakeClient {
    FakeClient::new()
        .with_account(support::USER, support::SECRET)
        .with_recovery_key(KEY)
}

fn check(core: &FakeCore, session: &Session<SignedIn>, typed: &str) -> Option<KeyCheckResult> {
    if let Some(work) = core.check_recovery_key(session, key(typed)) {
        block_on(work);
    }
    core.key_check().snapshot().result
}

#[test]
fn a_check_says_whether_it_is_the_key() {
    let client = client();
    let (core, session) = signed_in_core(&client);
    let pasted = format!(" {KEY}\n");
    assert_eq!(check(&core, &session, &pasted), Some(KeyCheckResult::Right));
    let other = check(&core, &session, "EsTj 9999");
    assert_eq!(other, Some(KeyCheckResult::Wrong));
    let nothing = check(&core, &session, "  ");
    assert_eq!(nothing, Some(KeyCheckResult::Missing));
    client.fail_next(Operation::CheckRecoveryKey, "secret-internal-detail");
    assert_eq!(check(&core, &session, KEY), Some(KeyCheckResult::Failed));
    core.clear_key_check();
    assert_eq!(core.key_check().snapshot().result, None);
}

#[test]
fn a_check_that_ends_after_signing_out_says_nothing() {
    let (core, session) = signed_in_core(&client());
    let work = core.check_recovery_key(&session, key(KEY)).expect("starts");
    assert!(core.check_recovery_key(&session, key(KEY)).is_none());
    let _ = block_on(core.sign_out(session));
    block_on(work);
    assert_eq!(*core.key_check().snapshot(), KeyCheckVm::default());
}

const fn long_ago() -> u64 {
    1_000
}

#[test]
fn a_changed_key_is_asked_for_until_it_is_put_off() {
    let (core, session) = restored(&client());
    core.set_wall_clock(long_ago);
    let change = core.change_recovery_key(&session, None).expect("starts");
    assert!(block_on(change).is_some());
    core.poll_encryption(&session);
    assert!(!core.key_check().snapshot().due);

    core.set_wall_clock(photon_core::runtime::unix_now_ms);
    core.poll_encryption(&session);
    assert!(core.key_check().snapshot().due);
    core.put_off_key_check(&session, PutOff::Later);
    core.poll_encryption(&session);
    assert!(!core.key_check().snapshot().due);
}
