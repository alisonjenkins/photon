//! The bridge for sync status: the core's `SyncApi` decides, this mirrors it for the banner.
//!
//! Each frame [`poll_sync`] hands the core the session token; the core takes in what sync
//! reported and, while sync is failed, hands back the restart to run. [`SyncState`] copies
//! each new `SyncVm`, changed only when it does, so the banner redraws only then.

use bevy::prelude::*;
use photon_api::sync::{SyncApi, SyncConnection, SyncVm};

use super::ClientHandle;
use super::session::SessionDriver;
use crate::runtime::AsyncBridge;

/// Where sync stands: the core's `SyncVm`, as a resource.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncState {
    vm: SyncVm,
    /// The view-model version last copied.
    version: u64,
}

impl SyncState {
    /// Where sync stands.
    #[must_use]
    pub const fn connection(&self) -> &SyncConnection {
        &self.vm.connection
    }

    /// Restarts of a failed sync since it last worked.
    #[must_use]
    pub const fn attempt(&self) -> u32 {
        self.vm.attempt
    }

    /// What the banner says, or `None` when it is hidden.
    #[must_use]
    pub fn banner(&self) -> Option<String> {
        self.vm.banner()
    }
}

/// Take in what sync reported, run the restart of a failed one, and copy a new view-model.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn poll_sync(
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    mut state: ResMut<SyncState>,
) {
    let core = client.core();
    if let Some(token) = driver.signed_in()
        && let Some(restart) = core.poll_sync(token)
    {
        bridge.run(restart);
    }
    let version = core.sync().version();
    if version != state.version {
        state.version = version;
        state.vm = (*core.sync().snapshot()).clone();
    }
}
