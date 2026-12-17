//! The bridge for typing notices, through the core's `TimelineApi`: the composer writes
//! [`SetTypingRequested`] as this account starts and stops typing, and [`TypingState`] mirrors
//! who else is typing in the open room, as the core's `TimelineVm` says.

use bevy::prelude::*;
use photon_api::timeline::TimelineApi;

use super::{BridgeSet, ClientHandle, SessionShown};
use crate::runtime::AsyncBridge;

/// Tell the open room `room_id` whether this account is typing.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SetTypingRequested {
    pub room_id: String,
    pub typing: bool,
}

/// Who else is typing in the open room.
#[derive(Resource, Debug, Default)]
pub struct TypingState {
    /// The room this state is about; it starts afresh whenever another room opens.
    pub room_id: Option<String>,
    /// Display names, in the order the homeserver gave them.
    pub others: Vec<String>,
}

/// The typing bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct TypingBridgePlugin;

impl Plugin for TypingBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SetTypingRequested>()
            .init_resource::<TypingState>()
            .add_systems(
                Update,
                (mirror_typing, send_typing).chain().after(BridgeSet),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_typing(
    shown: Res<SessionShown>,
    client: Res<ClientHandle>,
    mut typing: ResMut<TypingState>,
) {
    let signed_in = shown.is_signed_in();
    let vm = client.core().timeline().snapshot();
    let room_id = vm
        .room
        .as_ref()
        .map(|room| room.as_str().to_owned())
        .filter(|_| signed_in);
    let others: Vec<String> = if room_id.is_some() {
        vm.typing.iter().map(ToString::to_string).collect()
    } else {
        Vec::new()
    };
    if typing.room_id != room_id {
        typing.room_id = room_id;
    }
    if typing.others != others {
        typing.others = others;
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn send_typing(
    mut requests: MessageReader<SetTypingRequested>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    let core = client.core();
    for SetTypingRequested { room_id, typing } in requests.read() {
        let open = core.timeline().snapshot();
        if open.room.as_ref().map(photon_api::RoomId::as_str) != Some(room_id.as_str()) {
            tracing::debug!(%room_id, "typing notice for a room that is not open");
            continue;
        }
        bridge.spawn(core.set_typing(*typing), |(), _| {});
    }
}
