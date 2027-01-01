use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use keyring_core::{CredentialStore, Entry};
use tracing::{debug, warn};

use crate::error::{Result, SecretStoreError};
use crate::pieces::{self, Head};
use crate::{SENSITIVE_KEYS, SERVICE_NAME, SecretStore};

pub struct KeyringBackend {
    /// Keyring service name every entry is filed under.
    service: &'static str,
}

/// Build an OS-keyring `Entry` for `key` under `service`, mapping the (rare,
/// environment-level) construction failure into our own error type.
fn entry(service: &str, key: &str) -> Result<Entry> {
    install_store().map_err(SecretStoreError::Keyring)?;
    Entry::new(service, key).map_err(SecretStoreError::Keyring)
}

/// Make this OS's credential store keyring-core's default, once per process. A default that
/// is already set is kept, which is how the tests put an in-memory store in its place. A
/// failure is not remembered, so the next try opens the store again: the keyring daemon may
/// still be starting.
fn install_store() -> keyring_core::Result<()> {
    static INSTALL: Mutex<()> = Mutex::new(());
    let _one_at_a_time = INSTALL.lock().unwrap_or_else(PoisonError::into_inner);
    if keyring_core::get_default_store().is_none() {
        keyring_core::set_default_store(platform_store()?);
    }
    Ok(())
}

/// Held for one whole operation on the credential manager, which can report a saved credential as
/// missing while another thread writes a different one. That would read as "signed out".
#[cfg(windows)]
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static IN_USE: Mutex<()> = Mutex::new(());
    IN_USE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The Secret Service. It finds items by their `service` and `username` attributes, as
/// keyring 3 did, so secrets saved before keyring 4 still read back.
#[cfg(target_os = "linux")]
fn platform_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(zbus_secret_service_keyring_store::Store::new()?)
}

#[cfg(target_os = "macos")]
fn platform_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(apple_native_keyring_store::keychain::Store::new()?)
}

#[cfg(target_os = "windows")]
fn platform_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(windows_native_keyring_store::Store::new()?)
}

/// Encrypted by a key the system's own key store holds, in the app's private files.
#[cfg(target_os = "android")]
fn platform_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Ok(android_native_keyring_store::Store::new()?)
}

/// No OS keyring here yet, so the caller falls back to the encrypted file.
#[cfg(not(any(
    target_os = "android",
    target_os = "linux",
    target_os = "macos",
    target_os = "windows"
)))]
fn platform_store() -> keyring_core::Result<Arc<CredentialStore>> {
    Err(keyring_core::Error::NoDefaultStore)
}

/// How often, and how patiently, to try opening the keyring before giving up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenRetry {
    /// Tries in total, the first included. Zero is treated as one.
    pub attempts: u32,
    /// The wait before the second try; each later wait doubles it.
    pub first_delay: Duration,
}

impl Default for OpenRetry {
    /// Three tries over about three quarters of a second: long enough for a keyring daemon
    /// that is still starting, short enough not to hold up the sign-in screen.
    fn default() -> Self {
        Self {
            attempts: 3,
            first_delay: Duration::from_millis(250),
        }
    }
}

/// A probe entry name no other opener uses. With one shared name, two launches opening at the
/// same moment deleted each other's probe, and the loser reported the keyring as unusable.
fn probe_key() -> String {
    let nonce: u64 = rand::random();
    format!("__elementium_probe_{}_{nonce:016x}", std::process::id())
}

impl KeyringBackend {
    /// [`Self::try_new_with_service`], tried again per `retry` while it fails. A
    /// [`SecretStoreError::ProbeMismatch`] is not retried: a keyring that stores the wrong
    /// value will not start storing the right one.
    ///
    /// # Errors
    /// The last attempt's error.
    pub fn try_open_with_retry(service: &'static str, retry: OpenRetry) -> Result<Self> {
        let attempts = retry.attempts.max(1);
        let mut delay = retry.first_delay;
        for attempt in 1..attempts {
            match Self::try_new_with_service(service) {
                Ok(backend) => return Ok(backend),
                Err(error @ SecretStoreError::ProbeMismatch) => return Err(error),
                Err(error) => {
                    warn!(%error, attempt, attempts, "opening the OS keyring failed; trying again");
                    std::thread::sleep(delay);
                    delay = delay.saturating_mul(2);
                }
            }
        }
        Self::try_new_with_service(service)
    }

    /// Attempt to create a keyring backend under [`SERVICE_NAME`].
    ///
    /// # Errors
    /// Returns an error if the OS keyring cannot be reached, or the probe entry
    /// cannot be written, read back correctly, or deleted.
    pub fn try_new() -> Result<Self> {
        Self::try_new_with_service(SERVICE_NAME)
    }

    /// Attempt to create a keyring backend filed under `service` by testing
    /// read/write/delete of a probe entry. Returns `Err` if the OS keyring is unavailable.
    ///
    /// # Errors
    /// Returns an error if the OS keyring cannot be reached, or the probe entry
    /// cannot be written, read back correctly, or deleted.
    pub fn try_new_with_service(service: &'static str) -> Result<Self> {
        #[cfg(windows)]
        let _in_use = one_at_a_time();
        let test_key = probe_key();
        let test_value = "probe";

        let entry = entry(service, &test_key)?;

        entry
            .set_password(test_value)
            .map_err(SecretStoreError::Keyring)?;

        let readback = entry.get_password().map_err(SecretStoreError::Keyring)?;

        if readback != test_value {
            return Err(SecretStoreError::ProbeMismatch);
        }

        entry
            .delete_credential()
            .map_err(SecretStoreError::Keyring)?;

        debug!("OS keyring backend available");
        Ok(Self { service })
    }
}

impl KeyringBackend {
    /// What the entry `key` itself holds: a value, or the head of one kept in pieces.
    fn read(&self, key: &str) -> Result<Option<String>> {
        match entry(self.service, key)?.get_password() {
            Ok(stored) => Ok(Some(stored)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => {
                warn!("keyring get({key}) failed: {e}");
                Err(SecretStoreError::Keyring(e))
            }
        }
    }

    fn remove(&self, key: &str) -> Result<()> {
        match entry(self.service, key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()), // already gone
            Err(e) => Err(SecretStoreError::Keyring(e)),
        }
    }

    fn remove_pieces(&self, key: &str, head: Head) -> Result<()> {
        head.piece_keys(key)
            .try_for_each(|piece| self.remove(&piece))
    }

    /// Writes the pieces first and the head last, so the old value reads back until the new
    /// one is complete.
    fn set_in_pieces(&self, key: &str, value: &str) -> Result<()> {
        let pieces = pieces::split(value);
        let head = Head::new(rand::random(), pieces.len());
        let written = head
            .piece_keys(key)
            .zip(&pieces)
            .try_for_each(|(piece_key, piece)| {
                entry(self.service, &piece_key)?
                    .set_password(piece)
                    .map_err(SecretStoreError::Keyring)
            })
            .and_then(|()| {
                entry(self.service, key)?
                    .set_password(&head.encode())
                    .map_err(SecretStoreError::Keyring)
            });
        if written.is_err()
            && let Err(error) = self.remove_pieces(key, head)
        {
            warn!(%error, key, "pieces of a value that was not saved are left in the keyring");
        }
        written
    }
}

impl SecretStore for KeyringBackend {
    fn get(&self, key: &str) -> Result<Option<String>> {
        #[cfg(windows)]
        let _in_use = one_at_a_time();
        let Some(stored) = self.read(key)? else {
            return Ok(None);
        };
        let Some(head) = Head::parse(&stored) else {
            return Ok(Some(stored));
        };
        head.piece_keys(key)
            .map(|piece| self.read(&piece)?.ok_or(SecretStoreError::MissingPiece))
            .collect::<Result<String>>()
            .map(Some)
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        #[cfg(windows)]
        let _in_use = one_at_a_time();
        // A value that cannot be read is still replaced; only its pieces, if any, stay behind.
        let replaced = self
            .read(key)
            .ok()
            .flatten()
            .and_then(|stored| Head::parse(&stored));

        if pieces::looks_like_head(value) {
            self.set_in_pieces(key, value)?;
        } else {
            match entry(self.service, key)?.set_password(value) {
                Err(keyring_core::Error::TooLong(..)) => self.set_in_pieces(key, value)?,
                saved => saved.map_err(SecretStoreError::Keyring)?,
            }
        }

        if let Some(head) = replaced
            && let Err(error) = self.remove_pieces(key, head)
        {
            warn!(%error, key, "pieces of a replaced value are left in the keyring");
        }
        Ok(())
    }

    /// The head goes last, so a delete that fails half way can be tried again.
    fn delete(&self, key: &str) -> Result<()> {
        #[cfg(windows)]
        let _in_use = one_at_a_time();
        if let Some(head) = self.read(key)?.and_then(|stored| Head::parse(&stored)) {
            self.remove_pieces(key, head)?;
        }
        self.remove(key)
    }

    fn get_all(&self) -> Result<HashMap<String, String>> {
        let mut map = HashMap::new();
        for &key in SENSITIVE_KEYS {
            if let Some(val) = self.get(key)? {
                map.insert(key.to_string(), val);
            }
        }
        Ok(map)
    }
}
