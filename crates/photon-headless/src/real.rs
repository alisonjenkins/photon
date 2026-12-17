//! The core over the real Matrix client and the native call stack.

use std::sync::Arc;

use elementium_keyring::PlatformSecretStore;
use photon_core::Core;
use photon_core::client_port::{RealPort, RealPortConfig};
use photon_core::paths;
use photon_core::runtime::Executor;
use photon_core::session_meta::SessionMetaFile;
use photon_native::real::RealCallBuilder;

use crate::launch::{LaunchError, block_on, call_spawn, network_watch};
use crate::run::{Plan, run};

/// The variable that carries the test harness's passphrase for the encrypted secrets file.
#[cfg(feature = "test-control")]
const PASSPHRASE_ENV: &str = "ELEMENTIUM_TEST_SECRET_PASSPHRASE";

/// Opens the system keyring, or with the harness's passphrase the encrypted file. There is no
/// prompt to ask for a passphrase here.
fn open_secrets() -> Result<PlatformSecretStore, LaunchError> {
    #[cfg(feature = "test-control")]
    if let Some(passphrase) = std::env::var(PASSPHRASE_ENV)
        .ok()
        .filter(|passphrase| !passphrase.is_empty())
    {
        return PlatformSecretStore::open_default(&passphrase).map_err(LaunchError::Secrets);
    }
    PlatformSecretStore::open_secret_service().map_err(LaunchError::Secrets)
}

#[tracing::instrument(name = "headless.real", skip_all)]
pub fn launch(plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    // Opened here, off the runtime: the keyring may start a runtime of its own.
    let secrets = open_secrets()?;
    let port = RealPort::new(RealPortConfig {
        secrets: Arc::new(secrets),
        store: paths::default_store_location().ok_or(LaunchError::NoDataDir)?,
        device_name: elementium_types::product::DISPLAY_NAME.to_owned(),
        session_file: paths::default_session_meta_path().map(SessionMetaFile::new),
    })?;
    let builder = RealCallBuilder::new(Arc::new(port.clone()));
    let (core, signed_out) = Core::new(port);
    core.calls()
        .wire(Arc::new(builder), call_spawn(executor.spawner()));
    block_on(executor, run(core, signed_out, plan, network_watch()))
}
