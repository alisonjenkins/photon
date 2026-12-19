//! The connection banner: says when sync has lost the homeserver.
//!
//! The core decides what the banner says and restarts a sync that failed, waiting longer after
//! each failure; the client bridge mirrors that into [`SyncState`], and this draws it.

mod view;

use bevy::prelude::*;

use crate::client_bridge::{BridgeSet, poll_sync};

pub use crate::client_bridge::SyncState;
pub use photon_api::sync::{SyncConnection, SyncVm};
pub use view::SyncBannerViewPlugin;

/// Registers the state and the system. Needs the client bridge.
#[derive(Debug, Default, Clone, Copy)]
pub struct SyncBannerPlugin;

impl Plugin for SyncBannerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SyncState>()
            .add_systems(Update, poll_sync.after(BridgeSet));
    }
}
