//! Switching rooms mid-call, headless, against the client fake: the call stays with its room,
//! Ctrl+K picks another room from the keyboard while the room list is hidden, and
//! Ctrl+Shift+H goes back to the call's room.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_bevy::call::CallJoinRequested;
use photon_bevy::call::controls::{CallControlMsg, CallControlRequest};
use photon_bevy::client_bridge::{ClientHandle, OpenRoomRequested, RoomOpenState, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::focus::{FocusStop, OpenPanels, UiFocus};
use photon_bevy::ui::room_switcher::RoomSwitcher;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_api::Frontend;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::frontend::CallView;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const CALL_ROOM: &str = "!call:example.org";
const OTHER: &str = "!other:example.org";

fn room(id: &str, name: &str) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

#[derive(Resource, Default)]
struct Sent {
    joins: Vec<CallJoinRequested>,
    controls: Vec<CallControlRequest>,
}

fn collect(
    mut joins: MessageReader<CallJoinRequested>,
    mut controls: MessageReader<CallControlMsg>,
    mut sent: ResMut<Sent>,
) {
    sent.joins.extend(joins.read().cloned());
    sent.controls
        .extend(controls.read().map(|message| message.0.clone()));
}

fn open_room(world: &World) -> Option<String> {
    match world.resource::<RoomOpenState>() {
        RoomOpenState::Open(room) => Some(room.room_id.clone()),
        _ => None,
    }
}

fn open(app: &mut App, room_id: &str) {
    app.world_mut().write_message(OpenRoomRequested {
        room_id: room_id.to_owned(),
    });
    assert!(run_until(app, |w| open_room(w).as_deref() == Some(room_id)));
    app.update();
}

/// Signed in, the call's room open and its call connected.
fn in_a_call() -> App {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room(CALL_ROOM, "Standup"), vec![])
        .with_room(room(OTHER, "Random"), vec![]);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client))))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<Sent>()
        .add_systems(Update, collect);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .rows()
        .len()
        == 2));
    open(&mut app, CALL_ROOM);
    show_call(&mut app, CallStatus::Connected);
    app.update();
    app
}

fn tap(app: &mut App, keys: &[KeyCode]) {
    {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        for key in keys {
            input.press(*key);
        }
    }
    app.update();
    let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    for key in keys {
        input.release(*key);
    }
    input.clear();
}

fn ctrl(app: &mut App, key: KeyCode) {
    tap(app, &[KeyCode::ControlLeft, key]);
}

fn ctrl_shift(app: &mut App, key: KeyCode) {
    tap(app, &[KeyCode::ControlLeft, KeyCode::ShiftLeft, key]);
}

fn stop(app: &App) -> FocusStop {
    app.world().resource::<UiFocus>().stop
}

fn call_room(app: &App) -> Option<String> {
    app.world()
        .resource::<BevyFrontend>()
        .shown_call()
        .room
        .as_ref()
        .map(|room| room.as_str().to_owned())
}

#[test]
fn opening_another_room_keeps_the_call_in_its_room() {
    let mut app = in_a_call();

    open(&mut app, OTHER);

    assert_eq!(call_room(&app).as_deref(), Some(CALL_ROOM));
    assert_eq!(
        app.world().resource::<BevyFrontend>().shown_call().status,
        CallStatus::Connected
    );
    let sent = app.world().resource::<Sent>();
    assert!(sent.joins.is_empty(), "{:?}", sent.joins);
    assert!(sent.controls.is_empty(), "{:?}", sent.controls);
}

#[test]
fn tab_skips_the_room_list_while_it_is_hidden_by_the_call() {
    let mut app = in_a_call();

    let mut seen = Vec::new();
    for _ in 0..4 {
        tap(&mut app, &[KeyCode::Tab]);
        seen.push(stop(&app));
    }

    assert!(!seen.contains(&FocusStop::RoomList), "{seen:?}");
    tap(&mut app, &[KeyCode::Escape]);
    assert_ne!(stop(&app), FocusStop::RoomList);
}

#[test]
fn the_room_list_comes_back_to_tab_after_the_call() {
    let mut app = in_a_call();
    show_call(&mut app, CallStatus::Idle);
    app.update();

    tap(&mut app, &[KeyCode::Escape]);

    assert_eq!(stop(&app), FocusStop::RoomList);
}

#[test]
fn the_switcher_opens_another_room_and_the_call_stays() {
    let mut app = in_a_call();

    ctrl(&mut app, KeyCode::KeyK);
    assert!(app.world().resource::<OpenPanels>().room_switcher);
    assert_eq!(stop(&app), FocusStop::RoomSwitcher);
    assert_eq!(
        app.world().resource::<RoomSwitcher>().selected.as_deref(),
        Some(CALL_ROOM)
    );

    tap(&mut app, &[KeyCode::ArrowDown]);
    assert_eq!(
        app.world().resource::<RoomSwitcher>().selected.as_deref(),
        Some(OTHER)
    );
    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| open_room(w).as_deref() == Some(OTHER)));
    app.update();
    assert!(!app.world().resource::<OpenPanels>().room_switcher);
    assert_ne!(stop(&app), FocusStop::RoomSwitcher);
    assert_eq!(call_room(&app).as_deref(), Some(CALL_ROOM));
}

#[test]
fn escape_closes_the_switcher_without_switching() {
    let mut app = in_a_call();
    ctrl(&mut app, KeyCode::KeyK);
    tap(&mut app, &[KeyCode::ArrowDown]);

    tap(&mut app, &[KeyCode::Escape]);

    assert!(!app.world().resource::<OpenPanels>().room_switcher);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(open_room(app.world()).as_deref(), Some(CALL_ROOM));
}

#[test]
fn the_switcher_works_out_of_a_call_too() {
    let mut app = in_a_call();
    show_call(&mut app, CallStatus::Idle);
    app.update();

    ctrl(&mut app, KeyCode::KeyK);
    tap(&mut app, &[KeyCode::ArrowDown]);
    tap(&mut app, &[KeyCode::Enter]);

    assert!(run_until(&mut app, |w| open_room(w).as_deref() == Some(OTHER)));
}

#[test]
fn the_call_shortcut_goes_back_to_the_calls_room() {
    let mut app = in_a_call();
    open(&mut app, OTHER);

    ctrl_shift(&mut app, KeyCode::KeyH);

    assert!(run_until(&mut app, |w| open_room(w).as_deref() == Some(CALL_ROOM)));
    assert!(app.world().resource::<Sent>().joins.is_empty());
    assert!(
        app.world().resource::<Sent>().controls.is_empty(),
        "not left"
    );
}

#[test]
fn the_call_shortcut_leaves_from_the_calls_own_room() {
    let mut app = in_a_call();
    open(&mut app, OTHER);
    ctrl_shift(&mut app, KeyCode::KeyH);
    assert!(run_until(&mut app, |w| open_room(w).as_deref() == Some(CALL_ROOM)));

    ctrl_shift(&mut app, KeyCode::KeyH);
    app.update();

    assert_eq!(
        app.world().resource::<Sent>().controls,
        vec![CallControlRequest::Leave]
    );
    assert_eq!(call_room(&app).as_deref(), Some(CALL_ROOM));
}

/// Shows the GUI the call in `CALL_ROOM`, as the core does when it publishes one.
fn show_call(app: &mut App, status: CallStatus) {
    app.world_mut()
        .resource_mut::<BevyFrontend>()
        .call()
        .show_call(&CallVm {
            status,
            room: Some(photon_api::RoomId::new(CALL_ROOM)),
            ..CallVm::default()
        });
}
