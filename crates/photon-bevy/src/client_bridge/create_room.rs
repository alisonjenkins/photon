//! The bridge for creating a room: the dialog writes [`CreateRoomRequested`] and reads where
//! the request stands from [`RoomsActivity`](super::RoomsActivity). A room that is created is
//! opened straight away.

use bevy::prelude::*;
use photon_api::rooms::{NewRoom, RoomsApi};

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle, OpenRoomRequested};
use crate::runtime::AsyncBridge;

/// Ask to create a room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct CreateRoomRequested(pub NewRoom);

/// The create-room bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct CreateRoomBridgePlugin;

impl Plugin for CreateRoomBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CreateRoomRequested>()
            .add_systems(Update, handle_create_room.after(BridgeSet));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.create_room", skip_all)]
fn handle_create_room(
    mut requests: MessageReader<CreateRoomRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    let Some(CreateRoomRequested(room)) = requests.read().last().cloned() else {
        return;
    };
    let Some(session) = driver.signed_in() else {
        return;
    };
    bridge.spawn(
        client.core().create_room(session, room),
        |result, world: &mut World| {
            // The core ignores a request while one runs and records every other failure.
            if let Ok(room_id) = result {
                world.write_message(OpenRoomRequested {
                    room_id: room_id.to_string(),
                });
            }
        },
    );
}
