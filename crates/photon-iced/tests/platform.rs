//! The real account's wiring (spec 017, T029), over a private store and the encrypted secrets
//! file, so no keyring, homeserver, sound output or notification service is touched.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use elementium_platform::SecretStore;
use elementium_platform::SecretValue;
use elementium_platform::fake::FakeSecretStore;
use photon_api::share::ObsKeyState;
use photon_core::runtime::Executor;
use photon_iced::platform::{RealAccount, open_at};
use photon_native::wire::WireError;

/// Long enough for the executor to read the key from an in-memory store on a loaded machine.
const KEY_WAIT: Duration = Duration::from_secs(10);

/// The stream key a test keeps in the fake store; nothing of the user's.
const TEST_KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn open(dir: &tempfile::TempDir, executor: &Executor) -> Result<RealAccount, WireError> {
    open_with(dir, None, executor)
}

fn open_with(
    dir: &tempfile::TempDir,
    obs_secrets: Option<Arc<dyn SecretStore>>,
    executor: &Executor,
) -> Result<RealAccount, WireError> {
    open_at(
        "test-passphrase".to_owned(),
        dir.path().join("store"),
        None,
        obs_secrets,
        executor,
    )
}

fn obs_key(account: &RealAccount) -> Option<ObsKeyState> {
    account
        .core
        .calls()
        .vm()
        .snapshot()
        .obs_endpoint
        .as_ref()
        .map(|endpoint| endpoint.key.clone())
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
fn the_obs_page_without_a_store_says_there_is_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();

    let account = open(&dir, &executor).unwrap();

    let key = obs_key(&account);
    assert!(
        matches!(key, Some(ObsKeyState::Missing { .. })),
        "the page was started with no store, so it says there is no key: {key:?}"
    );
}

#[test]
fn the_obs_page_reads_its_key_from_the_store_it_is_given() {
    let dir = tempfile::tempdir().unwrap();
    let executor = Executor::new().unwrap();
    let store: Arc<dyn SecretStore> = Arc::new(FakeSecretStore::default());
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(store.set(
            "obs_whip_stream_key",
            SecretValue::new(TEST_KEY.as_bytes().to_vec()),
        ))
        .unwrap();

    let account = open_with(&dir, Some(store), &executor).unwrap();

    let started = Instant::now();
    while obs_key(&account) != Some(ObsKeyState::Ready) {
        assert!(
            started.elapsed() < KEY_WAIT,
            "the kept key never reached the page: {:?}",
            obs_key(&account)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let shown = format!("{:?}", account.core.calls().vm().snapshot());
    assert!(
        !shown.contains(TEST_KEY),
        "the call view-model must never carry the stream key"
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
