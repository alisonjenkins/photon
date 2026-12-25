//! The browser back-end both GUIs build the same way: the counterpart of `photon_native::wire`.
//!
//! [`wire`] opens nothing that can wait. The secret store opens on first use, or through the
//! vault the passphrase gate drives; the client starts on the page's thread.

use std::sync::Arc;

use photon_platform::{SecretStore, Traced};
use photon_types::CorrelationId;
use photon_core::client_port::{RealPort, RealPortConfig};
use photon_core::passphrase::VaultPort;
use photon_core::paths;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::store_lock::StoreLockError;

use crate::calls::WebCallBuilder;
use crate::client::WebClientPort;
use crate::secrets::{LazyWebSecrets, WebVault};

/// What the caller chooses.
#[derive(Default)]
pub struct Options {
    /// Opens the secret store with this passphrase and skips the prompt. For the test harness.
    pub secret_passphrase: Option<String>,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field(
                "secret_passphrase",
                &self.secret_passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Why the back-end could not be built.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("this browser gives no store for the client")]
    NoStore,
    #[error("the client's store is not available")]
    Store(#[from] StoreLockError),
}

/// The services around the browser's client.
pub struct Wired {
    /// The real client on the page's thread, as a `Send + Sync` port.
    pub port: WebClientPort,
    /// The secret store the client keeps its session in.
    pub secrets: Arc<dyn SecretStore>,
    /// The passphrase gate's way to create, unlock or forget the store; `None` when a
    /// passphrase was given, so there is nothing to ask.
    pub vault: Option<Arc<dyn VaultPort>>,
    /// Runs each call on the client's thread.
    pub calls: WebCallBuilder,
}

impl std::fmt::Debug for Wired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wired")
            .field("vault", &self.vault.is_some())
            .finish_non_exhaustive()
    }
}

/// The `IndexedDB` database the secrets are sealed in.
#[must_use]
pub fn secrets_database() -> String {
    format!("{}-secrets", photon_types::product::DATA_DIR_NAME)
}

/// The secret store, and the vault the prompt opens it through when no passphrase was given.
#[must_use]
pub fn secrets(passphrase: Option<String>) -> (LazyWebSecrets, Option<Arc<dyn VaultPort>>) {
    let prompted = passphrase.is_none();
    let secrets = LazyWebSecrets::new(secrets_database(), passphrase);
    let vault = prompted.then(|| WebVault::start(secrets.clone()));
    (secrets, vault)
}

/// Build the browser back-end over the default store. Call it on the page's thread.
///
/// # Errors
/// [`WireError`] when the browser has no store or the client cannot be set up.
pub fn wire(options: Options) -> Result<Wired, WireError> {
    let id = CorrelationId::default();
    let (store_secrets, vault) = secrets(options.secret_passphrase);
    let secrets: Arc<dyn SecretStore> = Arc::new(Traced::new(store_secrets, id));
    let store = paths::default_store_location().ok_or(WireError::NoStore)?;
    let session_file = paths::default_session_meta_path().map(SessionMetaFile::new);
    let real = RealPort::new(RealPortConfig {
        secrets: Arc::clone(&secrets),
        store,
        proxy: ProxySettings::system(),
        device_name: photon_types::product::DISPLAY_NAME.to_owned(),
        session_file,
    })?;
    let port = WebClientPort::start(real);
    let calls = port.call_builder();
    Ok(Wired {
        port,
        secrets,
        vault,
        calls,
    })
}
