//! The bridge for loading older history into the open room, through the core's `TimelineApi`:
//! the timeline view writes [`LoadOlderRequested`] when it is scrolled near the top, and reads
//! [`HistoryState`], a mirror of the core's `TimelineVm`. The older items reach
//! [`super::TimelineState`] with the rest of the timeline.

use bevy::prelude::*;
use photon_api::timeline::{TimelineApi, TimelineError};

use super::{BridgeSet, ClientHandle, RoomOpenState, SessionShown, TimelineState, mirror_rows};
use crate::client_port::ClientPortError;
use crate::runtime::AsyncBridge;

/// Ask for older history in the open room `room_id`.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct LoadOlderRequested {
    pub room_id: String,
}

/// Where loading older history in the open room stands.
#[derive(Resource, Debug, Default)]
pub struct HistoryState {
    /// The room this state is about; it starts afresh whenever another room opens.
    pub room_id: Option<String>,
    /// A request is with the homeserver; further requests are ignored until it finishes.
    pub loading: bool,
    /// The start of the room is loaded; further requests are ignored.
    pub reached_start: bool,
    pub error: Option<ClientPortError>,
}

/// The history bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct HistoryBridgePlugin;

impl Plugin for HistoryBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LoadOlderRequested>()
            .init_resource::<HistoryState>()
            .add_systems(
                Update,
                (handle_load_older, mirror_history).chain().after(BridgeSet),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_history(
    shown: Res<SessionShown>,
    open: Res<RoomOpenState>,
    client: Res<ClientHandle>,
    mut timeline: ResMut<TimelineState>,
    mut history: ResMut<HistoryState>,
) {
    let signed_in = shown.is_signed_in();
    // The core can change between the frame's copy of the rows and here (a load of older
    // history finishes on another thread); "at the start" over rows from before the page
    // would say they are all there is. So the rows are brought up to date first, and the
    // history is only taken from the version they were copied at.
    let vm = loop {
        if signed_in {
            mirror_rows(client.core(), &mut timeline);
        }
        let vm = client.core().timeline().snapshot();
        if !signed_in || client.core().timeline().version() == timeline.mirrored {
            break vm;
        }
    };
    // Only once the room is open: while it is still opening the client has no timeline to
    // page back in, so the view (which finds an empty list "near the top") must not ask.
    let opened = match &*open {
        RoomOpenState::Open(opened) if signed_in => Some(opened.room_id.as_str()),
        _ => None,
    };
    let room_id = vm
        .room
        .as_ref()
        .map(photon_api::RoomId::as_str)
        .filter(|room| Some(*room) == opened)
        .map(str::to_owned);
    if history.room_id != room_id {
        history.room_id = room_id;
    }
    if history.loading != vm.loading_older {
        history.loading = vm.loading_older;
    }
    if history.reached_start != vm.at_start {
        history.reached_start = vm.at_start;
    }
    if history.error.is_some() != vm.older_failed {
        history.error = vm.older_failed.then(|| ClientPortError::Failed {
            operation: "Loading older messages",
            source: Box::new(TimelineError::Failed {
                operation: "Loading older messages",
            }),
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.load_older", skip_all)]
fn handle_load_older(
    mut requests: MessageReader<LoadOlderRequested>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    let Some(LoadOlderRequested { room_id }) = requests.read().last().cloned() else {
        return;
    };
    let core = client.core();
    if core
        .timeline()
        .snapshot()
        .room
        .as_ref()
        .map(photon_api::RoomId::as_str)
        != Some(room_id.as_str())
    {
        tracing::debug!(%room_id, "older history asked for a room that is not open");
        return;
    }
    if let Some(loading) = core.load_older() {
        bridge.spawn(loading, |(), _| {});
    }
}

#[cfg(all(test, feature = "fake"))]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use bevy::ecs::system::RunSystemOnce;
    use elementium_client::fake::FakeClient;
    use photon_api::RoomId;
    use photon_api::UserId;
    use photon_api::session::{SessionState, SessionVm, UserSummary};
    use photon_api::timeline::TimelineVm;
    use photon_core::FakePort;
    use photon_core::client_port::OpenedRoom;

    use super::*;

    const ROOM: &str = "!a:example.org";

    /// A world with `ROOM` open whose rows were copied before the core's latest change.
    fn world_behind_the_core() -> World {
        let client = ClientHandle::new(Arc::new(FakePort::new(FakeClient::new())));
        let mirrored = client.core().timeline().version();
        client.core().timeline().publish(TimelineVm {
            room: Some(RoomId::new(ROOM)),
            at_start: true,
            ..TimelineVm::default()
        });
        let mut world = World::new();
        world.insert_resource(client);
        world.insert_resource(SessionShown::from_vm(SessionVm {
            state: SessionState::SignedIn,
            user: Some(UserSummary {
                user_id: UserId::new("@me:example.org"),
                session_id: elementium_client::CorrelationId::new(),
            }),
        }));
        world.insert_resource(RoomOpenState::Open(OpenedRoom {
            room_id: ROOM.to_owned(),
        }));
        world.insert_resource(TimelineState {
            mirrored,
            ..TimelineState::default()
        });
        world.init_resource::<HistoryState>();
        world
    }

    #[test]
    fn history_is_taken_with_the_rows_it_describes() {
        let mut world = world_behind_the_core();

        world
            .run_system_once(mirror_history)
            .expect("the system runs");

        // "At the start" with rows from before the last change would say the rows are all
        // there is.
        let version = world.resource::<ClientHandle>().core().timeline().version();
        assert_eq!(world.resource::<TimelineState>().mirrored, version);
        let history = world.resource::<HistoryState>();
        assert_eq!(history.room_id.as_deref(), Some(ROOM));
        assert!(history.reached_start);
    }
}
