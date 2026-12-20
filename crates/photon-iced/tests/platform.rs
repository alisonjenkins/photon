//! The real account's wiring (spec 017, T029), over a private store and the encrypted secrets
//! file, so no keyring, homeserver, sound output or notification service is touched.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use photon_core::runtime::Executor;
use photon_iced::platform::{RealAccount, open_at};
use photon_native::wire::WireError;

fn open(dir: &tempfile::TempDir, executor: &Executor) -> Result<RealAccount, WireError> {
    open_at(
        "test-passphrase".to_owned(),
        dir.path().join("store"),
        None,
        executor,
    )
}

#[test]
fn the_real_account_runs_calls_on_the_executor() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();

    let account = open(&dir, &executor).unwrap();

    assert!(
        account.core.calls().is_wired(),
        "a call on the real account needs the native call stack"
    );
}

#[test]
fn the_real_account_watches_who_is_in_the_open_rooms_call() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();

    let account = open(&dir, &executor).unwrap();

    assert!(
        account.core.calls().watches_presence(),
        "the join button counts who is in the open room's call"
    );
}

#[test]
fn notices_and_sounds_go_to_the_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();

    let account = open(&dir, &executor).unwrap();

    let alerts = format!("{:?}", account.alerts);
    assert!(
        alerts.contains("notifier: true") && alerts.contains("sounds: true"),
        "{alerts}"
    );
}

#[test]
fn a_second_launch_over_the_same_store_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();
    let first = open(&dir, &executor).unwrap();

    let second = open(&dir, &executor);

    assert!(matches!(second, Err(WireError::Store(_))), "{second:?}");
    drop(first);
}

#[test]
fn the_passphrase_is_not_printed() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();

    let account = open(&dir, &executor).unwrap();

    let text = format!("{account:?}");
    assert!(!text.contains("test-passphrase"), "{text}");
}
