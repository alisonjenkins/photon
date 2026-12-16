//! The app's call owner, headless over the platform fakes: a join request reaches `Connected`
//! with a remote participant subscribed, and leaving returns to `Idle` (US1). No device or
//! network is opened.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use photon_bevy::call::members::CallMembersRes;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use elementium_client::fake::FakeClient;
use elementium_platform::call_media::TrackKind;
use photon_api::RoomId;
use photon_api::calls::CallStatus as CallVmStatus;
use photon_bevy::call::controls::{CallControlMsg, CallControlRequest, ControlsStatus};
use photon_bevy::call::owner::fake::FakeCallBuilder;
use photon_bevy::call::owner::{CallOwner, CallOwnerPlugin};
use photon_bevy::call::state::CallState;
use photon_bevy::call::tiles::TileRoster;
use photon_bevy::call::{CallJoinRequested, CoreCallStatus};
use photon_bevy::client_bridge::ClientHandle;
use photon_bevy::client_port::FakePort;
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;

const ROOM: &str = "!call:example.test";

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        RuntimePlugin,
        CallOwnerPlugin::new(FakeCallBuilder),
    ));
    app.update();
    app
}

/// Updates until `done` holds, for at most five seconds, so a broken owner fails the test
/// instead of hanging it. `CallOwner::call` reads the call task's live report, which can land
/// after this frame copied the controls into `ControlsStatus`; so it also waits for the copy
/// to match, and a test reads one report, not two.
fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        app.update();
        if done(app.world()) && controls_copied(app.world()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Whether the app's `ControlsStatus` is the controls of the call's latest report.
fn controls_copied(world: &World) -> bool {
    let live = world.resource::<CallOwner>().shared().detail().1.controls;
    *world.resource::<ControlsStatus>() == ControlsStatus::from(live)
}

fn status(app: &App) -> CoreCallStatus {
    app.world().resource::<CallOwner>().call()
}

fn join(app: &mut App) {
    app.world_mut().write_message(CallJoinRequested {
        room_id: ROOM.to_owned(),
    });
}

#[test]
fn a_join_request_connects_and_subscribes_to_the_remote_participant() {
    let mut app = app();
    join(&mut app);
    let connected = run_until(&mut app, |w| {
        let call = w.resource::<CallOwner>().call();
        call.state == CallState::Connected && call.participants > 0
    });
    assert!(
        connected,
        "never connected with a participant: {:?}",
        status(&app)
    );
    let call = status(&app);
    assert_eq!(call.room_id.as_deref(), Some(ROOM));
    assert_eq!(call.participants, 1, "one peer, two tracks, counted once");
    let controls = app.world().resource::<ControlsStatus>();
    assert!(controls.microphone_live && controls.camera_live);
}

#[test]
fn leaving_ends_the_call_and_a_second_call_can_follow() {
    let mut app = app();
    join(&mut app);
    assert!(run_until(&mut app, |w| w
        .resource::<CallOwner>()
        .call()
        .state
        == CallState::Connected));
    app.world_mut()
        .write_message(CallControlMsg::from(CallControlRequest::Leave));
    assert!(
        run_until(&mut app, |w| w.resource::<CallOwner>().call().state
            == CallState::Idle),
        "{:?}",
        status(&app)
    );
    assert!(!app.world().resource::<ControlsStatus>().microphone_live);
    join(&mut app);
    assert!(run_until(&mut app, |w| {
        let call = w.resource::<CallOwner>().call();
        call.state == CallState::Connected && call.participants == 1
    }));
}

/// Join and leave many times in one app: each time the call state settles, the controls the
/// app shows must already say the same thing, not lag a frame behind.
#[test]
fn the_controls_status_keeps_step_with_the_call_over_many_joins() {
    let mut app = app();
    for round in 0..30 {
        join(&mut app);
        assert!(run_until(&mut app, |w| w
            .resource::<CallOwner>()
            .call()
            .state
            == CallState::Connected));
        assert!(
            app.world().resource::<ControlsStatus>().microphone_live,
            "round {round}: connected but the microphone shows off"
        );
        app.world_mut()
            .write_message(CallControlMsg::from(CallControlRequest::Leave));
        assert!(run_until(&mut app, |w| w
            .resource::<CallOwner>()
            .call()
            .state
            == CallState::Idle));
        assert!(
            !app.world().resource::<ControlsStatus>().microphone_live,
            "round {round}: left but the microphone still shows live"
        );
    }
}

#[test]
fn muting_in_the_call_reaches_the_controls_status() {
    let mut app = app();
    join(&mut app);
    assert!(run_until(&mut app, |w| w
        .resource::<ControlsStatus>()
        .microphone_live));
    app.world_mut()
        .write_message(CallControlMsg::from(CallControlRequest::SetMuted(true)));
    assert!(run_until(&mut app, |w| !w
        .resource::<ControlsStatus>()
        .microphone_live));
    assert_eq!(status(&app).state, CallState::Connected);
}

#[test]
fn a_second_join_while_in_a_call_is_ignored() {
    let mut app = app();
    join(&mut app);
    assert!(run_until(&mut app, |w| w
        .resource::<CallOwner>()
        .call()
        .state
        == CallState::Connected));
    app.world_mut().write_message(CallJoinRequested {
        room_id: "!other:example.test".to_owned(),
    });
    for _ in 0..20 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    let call = status(&app);
    assert_eq!(call.room_id.as_deref(), Some(ROOM));
    assert_eq!(call.state, CallState::Connected);
}

#[test]
fn the_members_list_this_device_and_the_peer_and_empties_on_leave() {
    let mut app = app();
    assert_eq!(app.world().resource::<CallMembersRes>().lines().len(), 0);
    join(&mut app);
    let listed = run_until(&mut app, |w| {
        w.resource::<CallMembersRes>().lines().len() == 2
    });
    assert!(
        listed,
        "members: {:?}",
        app.world().resource::<CallMembersRes>()
    );
    let lines = app.world().resource::<CallMembersRes>().lines();
    assert!(lines[0].ends_with("(you)"), "{lines:?}");
    assert_eq!(lines[1], "@peer:example.test");

    app.world_mut()
        .write_message(CallControlMsg::from(CallControlRequest::Leave));
    assert!(
        run_until(&mut app, |w| w
            .resource::<CallMembersRes>()
            .lines()
            .is_empty()),
        "members stayed after leaving"
    );
}

fn roster_has_camera(w: &World, local: bool) -> bool {
    w.resource::<TileRoster>()
        .tracks()
        .iter()
        .any(|t| t.participant.is_none() == local && t.kind == TrackKind::Camera)
}

#[test]
fn the_tile_roster_follows_the_call_and_empties_on_leave() {
    let mut app = app();
    assert!(app.world().resource::<TileRoster>().tracks().is_empty());
    join(&mut app);
    let tiled = run_until(&mut app, |w| {
        roster_has_camera(w, true) && roster_has_camera(w, false)
    });
    assert!(
        tiled,
        "no local and remote camera tiles: {:?}",
        app.world().resource::<TileRoster>().tracks()
    );
    assert!(
        app.world()
            .resource::<TileRoster>()
            .tracks()
            .iter()
            .all(|t| matches!(t.kind, TrackKind::Camera | TrackKind::Screen)),
        "only video tracks get tiles"
    );

    // A new snapshot with the same tracks must not mark the roster changed.
    let before = app.world().resource_ref::<TileRoster>().last_changed();
    app.world_mut()
        .write_message(CallControlMsg::from(CallControlRequest::SetMuted(true)));
    assert!(
        run_until(&mut app, |w| !w
            .resource::<ControlsStatus>()
            .microphone_live),
        "the mute never reached the controls status"
    );
    assert_eq!(
        app.world().resource_ref::<TileRoster>().last_changed(),
        before,
        "an unchanged track set must not touch the roster"
    );

    app.world_mut()
        .write_message(CallControlMsg::from(CallControlRequest::Leave));
    assert!(
        run_until(&mut app, |w| w.resource::<TileRoster>().tracks().is_empty()),
        "roster kept tracks after leaving: {:?}",
        app.world().resource::<TileRoster>().tracks()
    );
}

/// The app's call and the core's `CallApi` are one call: a join from the Bevy side runs in
/// the core's call task, so the core's view model shows it and a second join through either
/// side is busy.
#[test]
fn a_call_joined_in_the_app_is_the_core_s_call() {
    let mut app = App::new();
    let handle = ClientHandle::new(Arc::new(FakePort::new(FakeClient::new())));
    let core = Arc::clone(handle.core());
    app.add_plugins((
        MinimalPlugins,
        RuntimePlugin,
        CallOwnerPlugin::new(FakeCallBuilder),
    ))
    .insert_resource(handle);
    app.update();
    join(&mut app);
    let connected = run_until(&mut app, |_| {
        core.calls().vm().snapshot().status == CallVmStatus::Connected
    });
    assert!(
        connected,
        "the core never saw the call connect: {:?}",
        core.calls().vm().snapshot()
    );
    assert_eq!(core.calls().vm().snapshot().room, Some(RoomId::new(ROOM)));
    assert!(
        !core.calls().can_start(),
        "the core would start a second call beside the app's"
    );

    app.world_mut()
        .write_message(CallControlMsg(CallControlRequest::Leave));
    let idle = run_until(&mut app, |_| {
        core.calls().vm().snapshot().status == CallVmStatus::Idle && core.calls().can_start()
    });
    assert!(
        idle,
        "the core never saw the call end: {:?}",
        core.calls().vm().snapshot()
    );
}

/// The Bevy GUI is shown the call as the core publishes it: the call bar and the room header
/// draw from what the call panel holds, so a join must reach it, and so must the leave.
#[test]
fn the_call_panel_is_shown_the_call_the_core_publishes() {
    let mut app = app();
    join(&mut app);
    let connected = run_until(&mut app, |w| {
        w.resource::<BevyFrontend>().shown_call().status == CallVmStatus::Connected
    });
    assert!(
        connected,
        "the call panel never showed the call connected: {:?}",
        app.world().resource::<BevyFrontend>().shown_call()
    );
    assert_eq!(
        app.world().resource::<BevyFrontend>().shown_call().room,
        Some(RoomId::new(ROOM))
    );

    app.world_mut()
        .write_message(CallControlMsg(CallControlRequest::Leave));
    let idle = run_until(&mut app, |w| {
        w.resource::<BevyFrontend>().shown_call().status == CallVmStatus::Idle
    });
    assert!(
        idle,
        "the call panel never showed the call end: {:?}",
        app.world().resource::<BevyFrontend>().shown_call()
    );
}
