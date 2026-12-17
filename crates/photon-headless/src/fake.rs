//! The core over the in-memory client, signed in as a made-up account.

use std::sync::Arc;

use elementium_client::fake::FakeClient;
use photon_core::runtime::Executor;
use photon_core::{Core, FakePort};

use crate::launch::{LaunchError, block_on, call_spawn, network_watch};
use crate::run::{Plan, run};

const USER: &str = "@headless:example.org";
const PASSWORD: &str = "fake-password";

#[tracing::instrument(name = "headless.fake", skip_all)]
pub fn launch(plan: Plan, executor: &Executor) -> Result<(), LaunchError> {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    let signing_in = client.clone();
    // Saved, so the core's restore finds a session to take up.
    block_on(executor, async move {
        signing_in.sign_in_with_password(USER, PASSWORD).await
    })?
    .map_err(LaunchError::FakeSignIn)?;
    let port = FakePort::new(client);
    let builder = port.call_builder();
    let (core, signed_out) = Core::new(port);
    core.calls()
        .wire(Arc::new(builder), call_spawn(executor.spawner()));
    block_on(executor, run(core, signed_out, plan, network_watch()))
}
