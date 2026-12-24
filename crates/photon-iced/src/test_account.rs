//! The core over a test account's real Matrix connection, for the measuring harness.
//!
//! The harness gives the process a private home, a dead D-Bus and a test passphrase, then
//! seeds the account by signing in with another frontend. This back-end only restores that
//! saved session: it opens the encrypted secrets file, never Secret Service, and refuses to
//! start without the passphrase so it cannot reach a user's keyring by accident.

use std::sync::Arc;

use photon_keyring::PlatformSecretStore;
use photon_api::session::{Session, SignedOut};
use photon_core::Core;
use photon_core::client_port::{RealPort, RealPortConfig};
use photon_core::paths;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::FsStorage;

/// The variable that carries the test passphrase for the encrypted secrets file.
pub const PASSPHRASE_ENV: &str = "PHOTON_TEST_SECRET_PASSPHRASE";

/// The core over the test account's real client.
pub type TestAccountCore = Core<RealPort>;

/// Why the test account did not start.
#[derive(Debug, thiserror::Error)]
pub enum TestAccountError {
    #[error(
        "--test-account runs only inside the measuring harness: set {PASSPHRASE_ENV} to the \
         test passphrase"
    )]
    NoPassphrase,
    #[error("the encrypted secrets file did not open")]
    Secrets(#[source] photon_keyring::error::SecretStoreError),
    #[error("this platform gives no data directory for the client's store")]
    NoDataDir,
    /// Another Photon has the store, or its lock could not be taken.
    #[error(transparent)]
    Store(#[from] photon_core::store_lock::StoreLockError),
}

/// The passphrase from `value`, the content of [`PASSPHRASE_ENV`].
///
/// # Errors
/// [`TestAccountError::NoPassphrase`] when it is unset or empty.
pub fn passphrase(value: Option<String>) -> Result<String, TestAccountError> {
    value
        .filter(|value| !value.is_empty())
        .ok_or(TestAccountError::NoPassphrase)
}

/// The core over the test account saved under this process's data and config directories.
///
/// # Errors
/// [`TestAccountError`] when the passphrase is missing, the secrets file does not open,
/// there is no data directory, or another Photon has the store.
#[tracing::instrument(name = "iced.test_account", skip_all)]
pub fn core() -> Result<(TestAccountCore, Session<SignedOut>), TestAccountError> {
    let passphrase = passphrase(std::env::var(PASSPHRASE_ENV).ok())?;
    let secrets =
        PlatformSecretStore::open_encrypted_file(&passphrase).map_err(TestAccountError::Secrets)?;
    let store = paths::default_store_location().ok_or(TestAccountError::NoDataDir)?;
    let port = RealPort::new(RealPortConfig {
        secrets: Arc::new(secrets),
        store,
        proxy: ProxySettings::kept_in(Arc::new(FsStorage), paths::default_settings_dir()),
        device_name: photon_types::product::DISPLAY_NAME.to_owned(),
        session_file: paths::default_session_meta_path().map(SessionMetaFile::new),
    })?;
    tracing::info!("opened the test account's secrets file");
    Ok(Core::new(port))
}
