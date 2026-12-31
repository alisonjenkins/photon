//! The core over the real Matrix client and the native call stack.

use std::path::{Path, PathBuf};

#[cfg(feature = "test-control")]
use photon_api::session::Password;
use photon_api::session::PasswordSignIn;
use photon_core::Core;
use photon_core::paths;
use photon_core::runtime::Executor;
use photon_core::session_meta::SessionMetaFile;
use photon_native::wire::{Options, WireError, Wired, wire, wire_at};

use crate::launch::{LaunchError, block_on, call_spawn};
use crate::run::{Plan, run};

/// The variable that carries the test harness's passphrase for the encrypted secrets file.
#[cfg(feature = "test-control")]
const PASSPHRASE_ENV: &str = "PHOTON_TEST_SECRET_PASSPHRASE";

/// The harness's passphrase; with none, the system keyring. There is no prompt to ask for one.
#[cfg_attr(
    not(feature = "test-control"),
    allow(
        clippy::missing_const_for_fn,
        reason = "only the test-control body reads the environment"
    )
)]
fn secret_passphrase() -> Option<String> {
    #[cfg(feature = "test-control")]
    return std::env::var(PASSPHRASE_ENV)
        .ok()
        .filter(|passphrase| !passphrase.is_empty());
    #[cfg(not(feature = "test-control"))]
    None
}

/// The directory the harness wants everything of this client kept in, so that two clients can
/// run in one account. Windows gives no way to move the default one from outside.
#[cfg_attr(
    not(feature = "test-control"),
    allow(
        clippy::missing_const_for_fn,
        reason = "only the test-control body reads the environment"
    )
)]
fn private_data_dir() -> Option<PathBuf> {
    #[cfg(feature = "test-control")]
    return std::env::var_os("PHOTON_TEST_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    #[cfg(not(feature = "test-control"))]
    None
}

/// The back-end with its store, session, settings and secrets all under `dir`.
fn wire_under(dir: &Path, options: Options) -> Result<Wired, WireError> {
    let session = paths::session_meta_path_in(dir);
    let settings = session.parent().map(Path::to_path_buf);
    let options = Options {
        secrets_file: Some(dir.join("secrets.enc")),
        ..options
    };
    wire_at(
        options,
        paths::store_location_in(dir),
        Some(SessionMetaFile::new(session)),
        settings,
    )
}

/// The account the test harness wants signed in, from its environment.
#[cfg_attr(
    not(feature = "test-control"),
    allow(
        clippy::missing_const_for_fn,
        reason = "only the test-control body reads the environment"
    )
)]
fn test_account() -> Option<PasswordSignIn> {
    #[cfg(feature = "test-control")]
    return Some(PasswordSignIn {
        homeserver: std::env::var("PHOTON_TEST_HOMESERVER").ok()?,
        username: std::env::var("PHOTON_TEST_USER").ok()?,
        password: Password::new(std::env::var("PHOTON_TEST_PASSWORD").ok()?),
    });
    #[cfg(not(feature = "test-control"))]
    None
}

#[tracing::instrument(name = "headless.real", skip_all)]
pub fn launch(mut plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    plan.sign_in = test_account();
    let options = Options {
        secret_passphrase: secret_passphrase(),
        secrets_file: None,
        // Nothing here shows a window to open a room in.
        on_notification_click: std::sync::Arc::new(|_, _| {}),
    };
    let wired = match private_data_dir() {
        Some(dir) => wire_under(&dir, options),
        None => wire(options),
    }?;
    let (core, signed_out) = Core::new(wired.port);
    core.calls().wire(
        std::sync::Arc::new(wired.calls),
        call_spawn(executor.spawner()),
    );
    block_on(executor, run(core, signed_out, plan, wired.network))
}
