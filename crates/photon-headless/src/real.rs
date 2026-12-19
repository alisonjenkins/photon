//! The core over the real Matrix client and the native call stack.

use photon_core::Core;
use photon_core::runtime::Executor;
use photon_native::wire::{Options, wire};

use crate::launch::{LaunchError, block_on, call_spawn};
use crate::run::{Plan, run};

/// The variable that carries the test harness's passphrase for the encrypted secrets file.
#[cfg(feature = "test-control")]
const PASSPHRASE_ENV: &str = "ELEMENTIUM_TEST_SECRET_PASSPHRASE";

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

#[tracing::instrument(name = "headless.real", skip_all)]
pub fn launch(plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    let wired = wire(Options {
        secret_passphrase: secret_passphrase(),
        // Nothing here shows a window to open a room in.
        on_notification_click: std::sync::Arc::new(|_| {}),
    })?;
    let (core, signed_out) = Core::new(wired.port);
    core.calls().wire(
        std::sync::Arc::new(wired.calls),
        call_spawn(executor.spawner()),
    );
    block_on(executor, run(core, signed_out, plan, wired.network))
}
