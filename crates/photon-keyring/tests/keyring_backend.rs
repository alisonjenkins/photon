//! `KeyringBackend` against an in-memory credential store, never the OS keyring or D-Bus.
//!
//! `keyring_core` routes every `Entry` through one process-wide default store. This
//! file installs an in-memory store before any entry is made, so every read, write and delete
//! lands in a `HashMap` owned by the test. Each test binary is its own process, so the store
//! never leaks into another test file.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Once, OnceLock};

use keyring_core::api::{CredentialApi, CredentialStoreApi};
use keyring_core::{Credential, CredentialStore, Entry};
use photon_keyring::SecretStore;
use photon_keyring::keyring_backend::KeyringBackend;

type Store = Arc<Mutex<HashMap<(String, String), Vec<u8>>>>;

/// One credential handle onto the shared map. Entries are looked up by service and user.
struct MemCredential {
    store: Store,
    service: String,
    user: String,
}

impl MemCredential {
    fn slot(&self) -> (String, String) {
        (self.service.clone(), self.user.clone())
    }
}

/// The most one Windows credential holds, in bytes.
const WINDOWS_LIMIT: u32 = 2560;

impl CredentialApi for MemCredential {
    /// As Windows does: a password is kept as UTF-16 and refused past the limit.
    fn set_password(&self, password: &str) -> keyring_core::Result<()> {
        let bytes = password.encode_utf16().count().saturating_mul(2);
        if bytes > usize::try_from(WINDOWS_LIMIT).expect("fits") {
            return Err(keyring_core::Error::TooLong(
                "password".to_owned(),
                WINDOWS_LIMIT,
            ));
        }
        self.set_secret(password.as_bytes())
    }

    fn set_secret(&self, secret: &[u8]) -> keyring_core::Result<()> {
        self.store
            .lock()
            .expect("store lock")
            .insert(self.slot(), secret.to_vec());
        Ok(())
    }

    fn get_secret(&self) -> keyring_core::Result<Vec<u8>> {
        self.store
            .lock()
            .expect("store lock")
            .get(&self.slot())
            .cloned()
            .ok_or(keyring_core::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring_core::Result<()> {
        let removed = self.store.lock().expect("store lock").remove(&self.slot());
        match removed {
            Some(_) => Ok(()),
            None => Err(keyring_core::Error::NoEntry),
        }
    }

    fn get_credential(&self) -> keyring_core::Result<Option<Arc<Credential>>> {
        self.get_secret().map(|_| None)
    }

    fn get_specifiers(&self) -> Option<(String, String)> {
        Some(self.slot())
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct MemStore {
    store: Store,
}

impl CredentialStoreApi for MemStore {
    fn vendor(&self) -> String {
        "in-memory test store".to_owned()
    }

    fn id(&self) -> String {
        "test".to_owned()
    }

    fn build(
        &self,
        service: &str,
        user: &str,
        _modifiers: Option<&HashMap<&str, &str>>,
    ) -> keyring_core::Result<Entry> {
        Ok(Entry::new_with_credential(Arc::new(MemCredential {
            store: Arc::clone(&self.store),
            service: service.to_owned(),
            user: user.to_owned(),
        })))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

static INSTALL: Once = Once::new();

static STORE: OnceLock<Store> = OnceLock::new();

/// The names of the stored entries that belong to `key`.
fn entries_of(key: &str) -> Vec<String> {
    let store = STORE.get().expect("installed").lock().expect("store lock");
    let mut users: Vec<String> = store
        .keys()
        .map(|(_, user)| user.clone())
        .filter(|user| user.starts_with(key))
        .collect();
    drop(store);
    users.sort();
    users
}

/// One backend per process; the probe itself is covered in `keyring_probe.rs`.
static BACKEND: OnceLock<KeyringBackend> = OnceLock::new();

/// Install the in-memory store once for this process, before any test makes an entry.
fn backend() -> &'static KeyringBackend {
    INSTALL.call_once(|| {
        let store: Arc<CredentialStore> = Arc::new(MemStore {
            store: Arc::clone(STORE.get_or_init(Store::default)),
        });
        keyring_core::set_default_store(store);
    });
    BACKEND.get_or_init(|| {
        KeyringBackend::try_new_with_service("photon-keyring-test").expect("fake keyring probe")
    })
}

#[test]
fn set_then_get_round_trips_the_exact_value() {
    let backend = backend();
    backend.set("mx_round_trip", "syt_value_one").unwrap();
    assert_eq!(
        backend.get("mx_round_trip").unwrap(),
        Some("syt_value_one".to_owned())
    );
}

#[test]
fn get_of_an_unknown_key_is_none_not_an_empty_value() {
    let backend = backend();
    assert_eq!(backend.get("mx_never_set").unwrap(), None);
}

#[test]
fn set_overwrites_and_get_returns_the_latest_value() {
    let backend = backend();
    backend.set("mx_overwrite", "first").unwrap();
    backend.set("mx_overwrite", "second").unwrap();
    assert_eq!(
        backend.get("mx_overwrite").unwrap(),
        Some("second".to_owned())
    );
}

#[test]
fn delete_removes_the_entry() {
    let backend = backend();
    backend.set("mx_delete", "to_remove").unwrap();
    backend.delete("mx_delete").unwrap();
    assert_eq!(backend.get("mx_delete").unwrap(), None);
}

#[test]
fn get_all_returns_the_sensitive_keys_that_are_set_and_nothing_else() {
    let backend = backend();
    backend.set("mx_user_id", "@alice:example.test").unwrap();
    backend.set("mx_not_a_sensitive_key", "ignored").unwrap();
    backend.delete("mx_pickle_key").unwrap();

    let all = backend.get_all().unwrap();
    assert_eq!(
        all.get("mx_user_id").map(String::as_str),
        Some("@alice:example.test")
    );
    assert!(!all.contains_key("mx_not_a_sensitive_key"), "{all:?}");
    assert!(!all.contains_key("mx_pickle_key"), "{all:?}");
    assert!(all.keys().all(|key| !key.is_empty()), "{all:?}");
    assert_eq!(all.len(), 1, "{all:?}");
}

#[test]
fn delete_of_a_missing_entry_is_not_an_error() {
    let backend = backend();
    backend.delete("mx_already_gone").unwrap();
    assert_eq!(backend.get("mx_already_gone").unwrap(), None);
}

/// Longer than three Windows credentials, with characters of one, two and four UTF-8 bytes.
fn long_value(seed: &str) -> String {
    format!("{seed}é🔑").repeat(1000)
}

#[test]
fn a_value_too_long_for_one_credential_round_trips() {
    let backend = backend();
    let value = long_value("syt_");
    backend.set("mx_long", &value).unwrap();
    assert_eq!(backend.get("mx_long").unwrap(), Some(value));
    assert!(entries_of("mx_long").len() > 1);
}

#[test]
fn overwriting_a_long_value_leaves_no_old_pieces() {
    let backend = backend();
    backend.set("mx_shrinks", &long_value("old")).unwrap();
    let next = long_value("new!");
    backend.set("mx_shrinks", &next).unwrap();
    assert_eq!(backend.get("mx_shrinks").unwrap(), Some(next));
    backend.set("mx_shrinks", "short").unwrap();
    assert_eq!(backend.get("mx_shrinks").unwrap(), Some("short".to_owned()));
    assert_eq!(entries_of("mx_shrinks"), ["mx_shrinks"]);
}

#[test]
fn deleting_a_long_value_deletes_every_piece() {
    let backend = backend();
    backend.set("mx_long_gone", &long_value("syt_")).unwrap();
    backend.delete("mx_long_gone").unwrap();
    assert_eq!(backend.get("mx_long_gone").unwrap(), None);
    assert!(entries_of("mx_long_gone").is_empty());
}

#[test]
fn a_long_value_with_a_lost_piece_is_an_error_not_a_shorter_value() {
    let backend = backend();
    backend.set("mx_torn", &long_value("syt_")).unwrap();
    let piece = entries_of("mx_torn").pop().expect("a piece");
    Entry::new("photon-keyring-test", &piece)
        .and_then(|entry| entry.delete_credential())
        .unwrap();
    assert!(backend.get("mx_torn").is_err());
    // Signing out still clears what is left.
    backend.delete("mx_torn").unwrap();
    assert!(entries_of("mx_torn").is_empty());
}

#[test]
fn a_short_value_that_looks_like_a_split_one_round_trips() {
    let backend = backend();
    backend.set("mx_mimic_source", &long_value("syt_")).unwrap();
    let head = Entry::new("photon-keyring-test", "mx_mimic_source")
        .and_then(|entry| entry.get_password())
        .unwrap();
    backend.set("mx_mimic", &head).unwrap();
    assert_eq!(backend.get("mx_mimic").unwrap(), Some(head));
}
