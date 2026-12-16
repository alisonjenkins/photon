//! Builds the core over the back-end the command line chose and runs it to the end.

use std::sync::Arc;

use elementium_platform::NetworkWatch;
use photon_core::CallSpawn;
use photon_core::runtime::{Executor, Spawner};

use crate::cli::Options;
use crate::run::Plan;

/// Why the run could not start or did not finish.
#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("the async runtime did not start")]
    Runtime(#[source] std::io::Error),
    #[error("the run ended without a result; its task was lost")]
    TaskLost,
    #[cfg(not(feature = "fake"))]
    #[error("--fake needs a build with the `fake` feature")]
    NoFake,
    #[cfg(feature = "fake")]
    #[error("cannot sign in to the fake client")]
    FakeSignIn(#[source] elementium_client::fake::FakeError),
    #[cfg(not(target_os = "linux"))]
    #[error("photon-headless runs the real client on Linux only; use --fake")]
    NotLinux,
    #[cfg(target_os = "linux")]
    #[error("the secret store did not open")]
    Secrets(#[source] elementium_keyring::error::SecretStoreError),
    #[cfg(target_os = "linux")]
    #[error("this platform gives no data directory for the client's store")]
    NoDataDir,
    #[cfg(target_os = "linux")]
    #[error("the client's store is not available")]
    Store(#[from] photon_core::store_lock::StoreLockError),
}

/// Run the client as `options` say, until its time is up.
///
/// # Errors
/// [`LaunchError`] when the back-end cannot start.
pub fn launch(options: Options) -> Result<(), LaunchError> {
    let executor = Executor::new().map_err(LaunchError::Runtime)?;
    let plan = Plan {
        join: options.join,
        exit_after: options.exit_after,
    };
    tracing::info!(fake = options.fake, "photon-headless running");
    if options.fake {
        fake(plan, &executor)
    } else {
        real(plan, &executor)
    }
}

/// Run `task` on `executor` and wait for its result on this thread.
pub fn block_on<T: Send + 'static>(
    executor: &Executor,
    task: impl Future<Output = T> + Send + 'static,
) -> Result<T, LaunchError> {
    let (done, result) = std::sync::mpsc::channel();
    executor.spawn(async move {
        // The receiver outlives the task; it only waits for this one send.
        let _ = done.send(task.await);
    });
    result.recv().map_err(|_| LaunchError::TaskLost)
}

/// The host's network watch, so sync and calls reconnect as soon as the network changes.
#[must_use]
pub fn network_watch() -> Box<dyn NetworkWatch> {
    Box::new(elementium_network::OsNetworkWatch)
}

/// What starts a call task: the executor's own threads.
pub fn call_spawn(spawner: Spawner) -> CallSpawn {
    Arc::new(move |task| spawner.spawn(task))
}

#[cfg(feature = "fake")]
fn fake(plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    crate::fake::launch(plan, executor)
}

#[cfg(not(feature = "fake"))]
fn fake(_: Plan, _: &Executor) -> Result<(), LaunchError> {
    Err(LaunchError::NoFake)
}

#[cfg(target_os = "linux")]
fn real(plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    crate::real::launch(plan, executor)
}

#[cfg(not(target_os = "linux"))]
fn real(_: Plan, _: &Executor) -> Result<(), LaunchError> {
    Err(LaunchError::NotLinux)
}
