//! The bridge for the open room's member list: [`ToggleMembersRequested`] and
//! [`CloseMembersRequested`] go to the core's `MembersApi`, and [`mirror_members`] shows each
//! new list to the Bevy GUI's member panel.

use std::sync::Arc;

use bevy::prelude::*;
use photon_api::frontend::{Frontend, MembersView};
use photon_api::members::MembersApi;
use photon_api::timeline::TimelineApi;

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle};
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;

/// Open the open room's member list, or close it when it is already open.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct ToggleMembersRequested;

/// Ask to close the member list.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseMembersRequested;

/// The version of the core's list that [`mirror_members`] last copied.
#[derive(Resource, Debug, Default)]
struct MembersMirrored(Option<u64>);

/// The member list bridge's systems, in [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct MembersBridgePlugin;

impl Plugin for MembersBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ToggleMembersRequested>()
            .add_message::<CloseMembersRequested>()
            .init_resource::<MembersMirrored>()
            .add_systems(
                Update,
                (handle_toggle_members, handle_close_members, mirror_members)
                    .chain()
                    .in_set(BridgeSet),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.toggle_members", skip_all)]
fn handle_toggle_members(
    mut requests: MessageReader<ToggleMembersRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    // Two presses in one frame cancel out.
    if requests.read().count().is_multiple_of(2) {
        return;
    }
    let core = client.core();
    if core.members().snapshot().is_some() {
        core.close_members();
        return;
    }
    let Some(session) = driver.signed_in() else {
        tracing::debug!("member list asked for while signed out");
        return;
    };
    let Some(room) = core.timeline().snapshot().room.clone() else {
        tracing::debug!("member list asked for with no room open");
        return;
    };
    if let Some(read) = core.open_members(session, room) {
        bridge.run(read);
    }
    // Keep the members' presences fresh while the list is open. The core hands out one
    // refresh at a time and none once the list closes, so this loop ends with the list.
    let refresher = Arc::clone(core);
    bridge.run(async move {
        while let Some(refresh) = refresher.members_presence_refresh() {
            refresh.await;
        }
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_close_members(
    mut requests: MessageReader<CloseMembersRequested>,
    client: Res<ClientHandle>,
) {
    if requests.read().count() > 0 {
        client.core().close_members();
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_members(
    client: Res<ClientHandle>,
    mut seen: ResMut<MembersMirrored>,
    mut gui: ResMut<BevyFrontend>,
) {
    let members = client.core().members();
    let version = Some(members.version());
    if seen.0 != version {
        seen.0 = version;
        gui.members()
            .show_members(members.snapshot().as_ref().as_ref());
    }
}
