//! Secret-store keys from before the product was renamed to Photon.
//!
//! Keys used to start with `elementium.`. Reading a key that is missing falls back to its old
//! name and copies the value forward, so an existing sign-in survives the rename. The old copy
//! is left where it is, so a build from before the rename still finds it; deleting a key
//! deletes both names, so signing out leaves nothing behind.

use elementium_platform::{SecretDeleteError, SecretGetError, SecretStore, SecretValue};

/// Read `key`, or else `legacy`, writing a value found under `legacy` to `key` as well.
///
/// # Errors
/// The error for `key` when neither name holds a secret; any other error from either read.
pub async fn get(
    store: &dyn SecretStore,
    key: &str,
    legacy: &str,
) -> Result<SecretValue, SecretGetError> {
    let missing = match store.get(key).await {
        Err(missing @ SecretGetError::NotFound { .. }) => missing,
        found => return found,
    };
    let value = match store.get(legacy).await {
        Ok(value) => value,
        Err(SecretGetError::NotFound { .. }) => return Err(missing),
        Err(error) => return Err(error),
    };
    match store.set(key, value.clone()).await {
        Ok(()) => tracing::info!(key, legacy, "copied a secret forward from its old name"),
        // The value is still good; the copy is tried again on the next read.
        Err(error) => tracing::warn!(%error, key, legacy, "could not copy a secret forward from its old name"),
    }
    Ok(value)
}

/// Delete `key` and `legacy`.
///
/// # Errors
/// The first error other than [`SecretDeleteError::NotFound`]; `NotFound` for `key` when
/// neither name held a secret.
pub async fn delete(
    store: &dyn SecretStore,
    key: &str,
    legacy: &str,
) -> Result<(), SecretDeleteError> {
    let current = store.delete(key).await;
    let old = store.delete(legacy).await;
    match (current, old) {
        (Ok(()), Ok(()) | Err(SecretDeleteError::NotFound { .. }))
        | (Err(SecretDeleteError::NotFound { .. }), Ok(())) => Ok(()),
        (Err(error), _) | (Ok(()), Err(error)) => Err(error),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use elementium_platform::SecretSetError;
    use elementium_platform::fake::FakeSecretStore;

    use super::*;

    async fn stored(store: &FakeSecretStore, key: &str, value: &[u8]) {
        store.set(key, SecretValue::new(value.to_vec())).await.unwrap();
    }

    #[tokio::test]
    async fn reads_the_new_name_first() {
        let store = FakeSecretStore::default();
        stored(&store, "new", b"now").await;
        stored(&store, "old", b"before").await;

        let value = get(&store, "new", "old").await.unwrap();

        assert_eq!(value.expose(), b"now");
    }

    #[tokio::test]
    async fn copies_a_value_forward_from_the_old_name_and_keeps_the_old_copy() {
        let store = FakeSecretStore::default();
        stored(&store, "old", b"before").await;

        let value = get(&store, "new", "old").await.unwrap();

        assert_eq!(value.expose(), b"before");
        assert_eq!(store.get("new").await.unwrap().expose(), b"before");
        assert_eq!(store.get("old").await.unwrap().expose(), b"before");
    }

    #[tokio::test]
    async fn a_failed_copy_still_returns_the_old_value() {
        let store = FakeSecretStore::default();
        stored(&store, "old", b"before").await;
        store.set.set(SecretSetError::Locked);

        let value = get(&store, "new", "old").await.unwrap();

        assert_eq!(value.expose(), b"before");
        assert!(store.get("new").await.is_err());
    }

    #[tokio::test]
    async fn missing_under_both_names_is_not_found_for_the_new_name() {
        let store = FakeSecretStore::default();

        let error = get(&store, "new", "old").await.unwrap_err();

        assert!(
            matches!(error, SecretGetError::NotFound { ref key } if key == "new"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn an_error_reading_the_new_name_is_not_hidden_by_the_old_one() {
        let store = FakeSecretStore::default();
        stored(&store, "old", b"before").await;
        store.get.set(SecretGetError::Locked);

        let error = get(&store, "new", "old").await.unwrap_err();

        assert!(matches!(error, SecretGetError::Locked), "{error:?}");
    }

    #[tokio::test]
    async fn delete_removes_both_names() {
        let store = FakeSecretStore::default();
        stored(&store, "new", b"now").await;
        stored(&store, "old", b"before").await;

        delete(&store, "new", "old").await.unwrap();

        assert!(store.get("new").await.is_err());
        assert!(store.get("old").await.is_err());
    }

    #[tokio::test]
    async fn delete_of_only_the_old_name_succeeds() {
        let store = FakeSecretStore::default();
        stored(&store, "old", b"before").await;

        delete(&store, "new", "old").await.unwrap();

        assert!(store.get("old").await.is_err());
    }

    #[tokio::test]
    async fn delete_of_neither_is_not_found() {
        let store = FakeSecretStore::default();

        let error = delete(&store, "new", "old").await.unwrap_err();

        assert!(matches!(error, SecretDeleteError::NotFound { .. }), "{error:?}");
    }
}
