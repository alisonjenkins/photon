//! The room list, through the core's `RoomsApi`.
//!
//! The core drains the port's room-list diffs; [`mirror_rooms`] shows each new snapshot to the
//! Bevy GUI's room list panel, which is also where the dialogs read how creating a room,
//! starting a direct message and answering an invite stand.

use bevy::prelude::*;
use photon_api::frontend::{Frontend, RoomListView};
use photon_api::navigation::NavigationApi;
use photon_api::rooms::RoomsApi;

use super::session::SessionDriver;
use super::{ClientHandle, LoadRoomList};
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;

/// The versions of the core's snapshots that [`mirror_rooms`] last copied.
#[derive(Resource, Debug, Default)]
pub struct RoomsMirrored {
    list: u64,
    vm: u64,
    nav: u64,
    /// The room list is to be opened as soon as the driver holds the session.
    load_pending: bool,
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn load_room_list(
    mut requests: MessageReader<LoadRoomList>,
    mut seen: ResMut<RoomsMirrored>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    // The core reports the sign-in a moment before the driver holds the session token.
    if requests.read().count() > 0 {
        seen.load_pending = true;
    }
    if !seen.load_pending {
        return;
    }
    let Some(session) = driver.signed_in() else {
        return;
    };
    seen.load_pending = false;
    let room_list = client.core().start_room_list(session);
    bridge.run(async move {
        if let Err(failure) = room_list.await {
            tracing::warn!(%failure, "room list not opened");
        }
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn poll_room_list(client: Res<ClientHandle>, driver: Res<SessionDriver>) {
    if let Some(session) = driver.signed_in() {
        client.core().poll_room_list(session);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn mirror_rooms(
    client: Res<ClientHandle>,
    mut seen: ResMut<RoomsMirrored>,
    mut gui: ResMut<BevyFrontend>,
) {
    let core = client.core();
    let (list, vm) = (core.room_list(), core.rooms());
    if seen.list != list.version() || seen.vm != vm.version() {
        seen.list = list.version();
        seen.vm = vm.version();
        gui.room_list().show_rooms(&list.snapshot(), &vm.snapshot());
    }
    let nav = core.navigation();
    if seen.nav != nav.version() {
        seen.nav = nav.version();
        gui.room_list().show_nav(nav.snapshot());
    }
}
