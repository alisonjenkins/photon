//! The bridge for answering a room invite: the invite card writes [`AnswerInviteRequested`]
//! and reads where the answer stands from the room list panel's `RoomsVm`. An accepted invite
//! opens the room; a declined one closes it.

use bevy::prelude::*;
use photon_api::rooms::{Membership, RoomsApi};

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle, OpenRoomRequested, RoomOpenState};
use crate::frontend::ShownRooms;
use crate::runtime::AsyncBridge;

/// Join (`accept`) or turn down the invite to `room_id`.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct AnswerInviteRequested {
    pub room_id: String,
    pub accept: bool,
}

/// The invite bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct InviteBridgePlugin;

impl Plugin for InviteBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AnswerInviteRequested>().add_systems(
            Update,
            (handle_answer, follow_membership).chain().after(BridgeSet),
        );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.answer_invite", skip_all)]
fn handle_answer(
    mut requests: MessageReader<AnswerInviteRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    let Some(AnswerInviteRequested { room_id, accept }) = requests.read().last().cloned() else {
        return;
    };
    let (Some(session), Ok(room)) = (driver.signed_in(), client.core().parse_room_id(&room_id))
    else {
        return;
    };
    let answering = client.core().answer_invite(session, room, accept);
    bridge.run(async move {
        // The core records the answer and closes a declined invite's card.
        let _ = answering.await;
    });
}

/// An open invite that was answered, here or on another device, becomes the room or goes away.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn follow_membership(
    rooms: ShownRooms,
    client: Res<ClientHandle>,
    state: Res<RoomOpenState>,
    mut open: MessageWriter<OpenRoomRequested>,
) {
    // An error belongs to the invite it was about.
    if state.is_changed() && rooms.state().invite.failure.is_some() {
        client.core().forget_invite_failure();
    }
    let RoomOpenState::Invited { room_id } = &*state else {
        return;
    };
    if !rooms.state().loaded {
        return;
    }
    // A room gone from the list closes the card in the core.
    if let Some(room) = rooms.row(room_id)
        && room.membership != Membership::Invited
    {
        open.write(OpenRoomRequested {
            room_id: room_id.clone(),
        });
    }
}
