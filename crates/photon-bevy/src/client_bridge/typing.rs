//! Who else is typing, through the core's `TimelineApi`: [`TypingState`] mirrors who is typing
//! in the open room, as the core's `TimelineVm` says. This account's own notices go from the
//! composer straight to the core (`ui::typing`).

use bevy::prelude::*;
use photon_api::timeline::TimelineApi;

use super::{BridgeSet, ClientHandle, SessionShown};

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
        app.init_resource::<TypingState>()
            .add_systems(Update, mirror_typing.after(BridgeSet));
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
