//! `KeyringBackend` against the system's real keyring: a Secret Service daemon over D-Bus on
//! Linux, the Credential Manager on Windows.
//!
//! Windows always has one, so the tests run there. Elsewhere they are ignored by default: they
//! need a session bus with an unlocked Secret Service
//! (gnome-keyring, `KeePassXC`, ...). Run them with `just keyring-live`, which starts a
//! throwaway session bus and gnome-keyring. The in-memory tests elsewhere in this
//! directory cover the backend's logic. This one covers the transport, which is the
//! part the mocks cannot reach.
//!
//! Both a plain thread and a tokio worker are covered, because the keyring's sync API
//! blocks on D-Bus internally. A transport that needs, or refuses, an ambient async
//! runtime would pass one of these and fail the other.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use photon_keyring::SecretStore;
use photon_keyring::keyring_backend::KeyringBackend;

fn round_trip(service: &'static str) {
    let backend = KeyringBackend::try_new_with_service(service).expect("open the Secret Service");
    let key = "mx_access_token";
    // As long as a saved sign-in with two long tokens. One Windows credential holds 1280
    // characters.
    let secret = "s3cret value".repeat(400);
    backend.set(key, &secret).expect("set");
    // A second backend, as after a restart: the first one's memory cannot answer for the store.
    let reopened = KeyringBackend::try_new_with_service(service).expect("open it again");
    assert_eq!(reopened.get(key).expect("get"), Some(secret));
    backend.delete(key).expect("delete");
    assert_eq!(backend.get(key).expect("get after delete"), None);
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "needs a Secret Service daemon: run `just keyring-live`"
)]
fn a_secret_round_trips_through_the_secret_service_from_a_plain_thread() {
    round_trip("photon-keyring-live-test.plain");
}

#[tokio::test(flavor = "multi_thread")]
#[cfg_attr(
    not(windows),
    ignore = "needs a Secret Service daemon: run `just keyring-live`"
)]
async fn a_secret_round_trips_through_the_secret_service_from_a_tokio_worker() {
    round_trip("photon-keyring-live-test.tokio");
}
