//! The secret store every native binary opens the same way: the system keyring, or the encrypted
//! file where a passphrase is given, opened on first use rather than at build.

use std::sync::{Arc, Mutex, PoisonError};

use elementium_keyring::PlatformSecretStore;
use elementium_keyring::error::SecretStoreError;
use elementium_platform::{
    BoxError, BoxFuture, SecretStore,
    secret::{
        SecretDeleteError, SecretGetError, SecretSetError, SecretStoreCaps, SecretStoreKind,
        SecretValue,
    },
};

/// Why the store could not be opened.
#[derive(Debug, thiserror::Error)]
enum OpenError {
    /// The keyring failed even after retrying, and with no passphrase there is no encrypted
    /// file to fall back to. Not "locked": the keyring may simply not have answered, and
    /// calling that locked hid the real cause from the log.
    #[error(
        "the system keyring could not be opened and no passphrase is set for the encrypted file"
    )]
    KeyringUnavailable(#[source] SecretStoreError),
    #[error("could not open the platform secret store")]
    Open(#[source] SecretStoreError),
}

fn get_error(key: &str, error: OpenError) -> SecretGetError {
    SecretGetError::Backend {
        key: key.to_owned(),
        source: backend(error),
    }
}

fn set_error(key: &str, error: OpenError) -> SecretSetError {
    SecretSetError::Backend {
        key: key.to_owned(),
        source: backend(error),
    }
}

fn delete_error(key: &str, error: OpenError) -> SecretDeleteError {
    SecretDeleteError::Backend {
        key: key.to_owned(),
        source: backend(error),
    }
}

pub struct LazySecretStore {
    passphrase: Option<String>,
    opened: Mutex<Option<Arc<PlatformSecretStore>>>,
}

impl LazySecretStore {
    #[must_use]
    pub const fn new(passphrase: Option<String>) -> Self {
        Self {
            passphrase,
            opened: Mutex::new(None),
        }
    }

    /// The open store, opening it now if this is the first use. A failed open is not
    /// remembered, so the next call tries again.
    // The lock is held across the open on purpose: two first calls must not both open the
    // keyring.
    #[allow(clippy::significant_drop_tightening)]
    fn store(&self) -> Result<Arc<PlatformSecretStore>, OpenError> {
        let mut slot = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(store) = slot.as_ref() {
            return Ok(Arc::clone(store));
        }
        let store = match self.passphrase.as_deref() {
            Some(passphrase) => {
                PlatformSecretStore::open_default(passphrase).map_err(OpenError::Open)?
            }
            // Without a passphrase the encrypted file cannot open; the system keyring can.
            None => PlatformSecretStore::open_secret_service().map_err(|error| {
                tracing::warn!(%error, "Secret Service unavailable and no passphrase for the encrypted file");
                OpenError::KeyringUnavailable(error)
            })?,
        };
        let store = Arc::new(store);
        *slot = Some(Arc::clone(&store));
        Ok(store)
    }

    fn opened(&self) -> Option<Arc<PlatformSecretStore>> {
        self.opened
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn backend(error: OpenError) -> BoxError {
    Box::new(error)
}

impl SecretStore for LazySecretStore {
    fn capabilities(&self) -> SecretStoreCaps {
        SecretStoreCaps { persistent: true }
    }

    /// The open store's kind; before the first use, the preferred one (Secret Service),
    /// because finding out would open the keyring.
    fn kind(&self) -> SecretStoreKind {
        self.opened()
            .map_or(SecretStoreKind::SecretService, |store| store.kind())
    }

    fn get<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<SecretValue, SecretGetError>> {
        Box::pin(async move {
            match self.store() {
                Ok(store) => store.get(key).await,
                Err(error) => Err(get_error(key, error)),
            }
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> BoxFuture<'a, Result<(), SecretSetError>> {
        Box::pin(async move {
            match self.store() {
                Ok(store) => store.set(key, value).await,
                Err(error) => Err(set_error(key, error)),
            }
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretDeleteError>> {
        Box::pin(async move {
            match self.store() {
                Ok(store) => store.delete(key).await,
                Err(error) => Err(delete_error(key, error)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(error: &dyn std::error::Error) -> String {
        let mut text = error.to_string();
        let mut source = error.source();
        while let Some(cause) = source {
            text.push_str(": ");
            text.push_str(&cause.to_string());
            source = cause.source();
        }
        text
    }

    /// A keyring that failed to open is a backend failure that keeps its cause, not
    /// "locked": calling it locked sent the log reader after the wrong problem.
    #[test]
    fn a_keyring_that_would_not_open_is_reported_with_its_cause() {
        let unavailable = || OpenError::KeyringUnavailable(SecretStoreError::ProbeMismatch);

        let get = get_error("session", unavailable());
        assert!(matches!(get, SecretGetError::Backend { .. }), "{get:?}");
        assert!(
            chain(&get).contains("probe readback mismatch"),
            "{}",
            chain(&get)
        );

        let set = set_error("session", unavailable());
        assert!(matches!(set, SecretSetError::Backend { .. }), "{set:?}");

        let delete = delete_error("session", unavailable());
        assert!(
            matches!(delete, SecretDeleteError::Backend { .. }),
            "{delete:?}"
        );
    }
}
