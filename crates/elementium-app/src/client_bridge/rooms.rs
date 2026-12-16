//! The room list, through the core's `RoomsApi`.
//!
//! The core drains the port's room-list diffs; [`mirror_rooms`] shows each new snapshot to the
//! Bevy GUI's room list panel, and copies it into [`RoomsState`] (the summaries the panels still
//! read whole) and [`RoomsActivity`] (where creating a room, starting a direct message and
//! answering an invite stand).

use bevy::prelude::*;
use photon_api::frontend::{Frontend, RoomListView};
use photon_api::rooms::{Activity, InviteActivity, RoomsApi};

use super::session::SessionDriver;
use super::{ClientHandle, LoadRoomList, RoomsState};
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;

/// Where the user's room requests stand, as the core reports them.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct RoomsActivity {
    pub create: Activity,
    pub start_dm: Activity,
    pub invite: InviteActivity,
}

/// The versions of the core's snapshots that [`mirror_rooms`] last copied.
#[derive(Resource, Debug, Default)]
pub struct RoomsMirrored {
    summaries: u64,
    list: u64,
    vm: u64,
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
    bridge.spawn(
        client.core().start_room_list(session),
        |result, _: &mut World| {
            if let Err(failure) = result {
                tracing::warn!(%failure, "room list not opened");
            }
        },
    );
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
    mut rooms: ResMut<RoomsState>,
    mut activity: ResMut<RoomsActivity>,
    mut gui: ResMut<BevyFrontend>,
) {
    let core = client.core();
    let summaries = core.room_summaries();
    if seen.summaries != summaries.version() {
        seen.summaries = summaries.version();
        rooms.rooms.clone_from(&summaries.snapshot().0);
    }
    let (list, vm) = (core.room_list(), core.rooms());
    if seen.list != list.version() || seen.vm != vm.version() {
        seen.list = list.version();
        gui.room_list().show_rooms(&list.snapshot(), &vm.snapshot());
    }
    if seen.vm != vm.version() {
        seen.vm = vm.version();
        let vm = vm.snapshot();
        if rooms.loaded != vm.loaded {
            rooms.loaded = vm.loaded;
        }
        if rooms.error != vm.list_failure {
            rooms.error.clone_from(&vm.list_failure);
        }
        let next = RoomsActivity {
            create: vm.create.clone(),
            start_dm: vm.start_dm.clone(),
            invite: vm.invite.clone(),
        };
        if *activity != next {
            *activity = next;
        }
    }
}
