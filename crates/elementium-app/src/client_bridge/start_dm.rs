//! The bridge for starting a direct message: the dialog writes [`StartDmRequested`] and reads
//! where the request stands from [`RoomsActivity`](super::RoomsActivity). The direct message,
//! new or already there, is opened straight away.

use bevy::prelude::*;
use photon_api::rooms::RoomsApi;

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle, OpenRoomRequested};
use crate::runtime::AsyncBridge;

/// Ask to open a direct message with the Matrix user `user_id`.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct StartDmRequested {
    pub user_id: String,
}

/// The direct-message bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct StartDmBridgePlugin;

impl Plugin for StartDmBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartDmRequested>()
            .add_systems(Update, handle_start_dm.after(BridgeSet));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.start_dm", skip_all)]
fn handle_start_dm(
    mut requests: MessageReader<StartDmRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    let Some(StartDmRequested { user_id }) = requests.read().last().cloned() else {
        return;
    };
    let Some(session) = driver.signed_in() else {
        return;
    };
    bridge.spawn(
        client.core().start_dm(session, user_id),
        |result, world: &mut World| {
            // A refusal is recorded by the core; the dialog shows it.
            if let Ok(room_id) = result {
                world.write_message(OpenRoomRequested {
                    room_id: room_id.to_string(),
                });
            }
        },
    );
}
