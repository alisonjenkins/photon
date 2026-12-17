//! The connection banner: says when sync has lost the homeserver, and restarts a sync that
//! failed.
//!
//! An offline sync retries by itself, so the banner only reports it. A sync that stopped with
//! an error is started again, waiting longer after each failure ([`retry_delay`]).

mod view;

use bevy::prelude::*;
use photon_core::sync_retry::SyncMonitor;

use crate::client_bridge::{BridgeSet, ClientHandle, SessionShown};
use crate::runtime::AsyncBridge;

pub use photon_core::sync_retry::{
    FIRST_RETRY_DELAY, MAX_RETRY_DELAY, SyncConnection, SyncRetry, banner_text, retry_delay,
};
pub use view::SyncBannerViewPlugin;

/// Where sync stands and when a failed one restarts: the core's [`SyncMonitor`], as a resource.
///
/// Marked changed only when the connection does, so the banner redraws only then.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncState(SyncMonitor);

impl SyncState {
    /// Where sync stands.
    #[must_use]
    pub const fn connection(&self) -> &SyncConnection {
        self.0.connection()
    }

    /// The restarts of a failed sync.
    #[must_use]
    pub const fn retry(&self) -> &SyncRetry {
        self.0.retry()
    }
}

/// Registers the state and the systems. Needs the client bridge.
#[derive(Debug, Default, Clone, Copy)]
pub struct SyncBannerPlugin;

impl Plugin for SyncBannerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SyncState>().add_systems(
            Update,
            (poll_sync_status, restart_failed_sync)
                .chain()
                .after(BridgeSet),
        );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn poll_sync_status(
    shown: Res<SessionShown>,
    client: Res<ClientHandle>,
    time: Res<Time<Real>>,
    mut state: ResMut<SyncState>,
) {
    let before = state.connection().clone();
    if shown.is_signed_in() {
        while let Some(status) = client.port().poll_sync_status() {
            tracing::info!(?status, "sync status changed");
            state
                .bypass_change_detection()
                .0
                .on_status(status, time.elapsed());
        }
    } else {
        state.bypass_change_detection().0.reset();
    }
    if *state.connection() != before {
        state.set_changed();
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn restart_failed_sync(
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    time: Res<Time<Real>>,
    mut state: ResMut<SyncState>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    let now = time.elapsed();
    let state = state.bypass_change_detection();
    if let (Some(wake), Some(mut next)) = (state.0.wake_in(now), next) {
        // Wake for the retry even if nothing else happens until then.
        next.within(wake);
    }
    if let Some(attempt) = state.0.restart_due(now) {
        tracing::info!(attempt, "restarting failed sync");
        bridge.run(client.port().restart_sync());
    }
}
