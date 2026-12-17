//! The app as `main` assembles it, headless: the right pieces exist and the saved session is
//! tried at start-up. No window, no GPU, no homeserver.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use photon_bevy::assembly::{self, SetupError, build, build_logic, real_port_from};
use photon_bevy::client_bridge::{AuthState, ClientHandle, SessionShown, SignInError};
use photon_bevy::client_port::FakePort;
use photon_bevy::diagnostics_export::CallDiagnosticsLines;
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::ui::panel::ensure_scene_camera;
use photon_bevy::ui::{ChatLogicPlugin, ChatViewPlugin};
use elementium_client::fake::{FakeClient, Operation};
use photon_api::rooms::RoomsApi;
use photon_api::session::{SessionApi, SessionState};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";

fn client() -> FakeClient {
    FakeClient::new().with_account(USER, PASSWORD)
}

fn handle(client: &FakeClient) -> ClientHandle {
    ClientHandle::new(Arc::new(FakePort::new(client.clone())))
}

fn logic_app(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    build_logic(&mut app, handle(client));
    app
}

fn run_until(app: &mut App, mut done: impl FnMut(&World) -> bool) -> bool {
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

fn sign_in_once(client: &FakeClient) {
    bevy::tasks::block_on(client.sign_in_with_password(USER, PASSWORD)).expect("sign in");
}

#[test]
fn the_logic_half_registers_the_chat_screens_and_the_client() {
    let app = logic_app(&client());

    assert!(app.is_plugin_added::<ChatLogicPlugin>());
    assert!(app.world().contains_resource::<ClientHandle>());
    assert!(
        app.world()
            .contains_resource::<photon_bevy::runtime::AsyncBridge>()
    );
    assert!(app.world().contains_resource::<AuthState>());
}

#[test]
fn a_saved_session_is_restored_at_start_up_without_a_click() {
    let client = client();
    sign_in_once(&client);
    let mut app = logic_app(&client);

    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    assert!(matches!(
        app.world().resource::<AuthState>(),
        AuthState::SignedIn(info) if info.user_id == USER
    ));
    let shown = app.world().resource::<BevyFrontend>().shown_rooms();
    assert!(
        shown.state().loaded,
        "the room list panel is shown the list"
    );
    let core = app.world().resource::<ClientHandle>().core();
    assert_eq!(shown.rows(), &*core.room_list().snapshot());
}

#[test]
fn the_shown_session_follows_the_core_after_sign_in() {
    let client = client();
    sign_in_once(&client);
    let mut app = logic_app(&client);

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<AuthState>(),
        AuthState::SignedIn(_)
    )));
    let core = app.world().resource::<ClientHandle>().core();
    let snapshot = core.session().snapshot();
    let shown = app.world().resource::<SessionShown>();
    assert_eq!(shown.vm(), &*snapshot);
    assert!(shown.is_signed_in());
    assert!(matches!(shown.user(), Some(user) if user.user_id.to_string() == USER));
}

#[test]
fn with_nothing_saved_the_sign_in_panel_is_left_without_an_error() {
    let client = client();
    let mut app = logic_app(&client);
    let before = app
        .world()
        .resource::<ClientHandle>()
        .core()
        .session()
        .version();

    // The restore ran in the core and found nothing. The core shows SigningIn when the restore
    // starts and SignedOut when it ends, on the async runtime; the fake ends at once, and the
    // app copies only the latest state each frame, so SigningIn may never reach AuthState.
    // The core's own state is checked instead, then the frame that copies it.
    assert!(run_until(&mut app, |w| {
        let session = w.resource::<ClientHandle>().core().session();
        session.version() > before && session.snapshot().state == SessionState::SignedOut
    }));
    // One more frame copies the core's last state into the app.
    app.update();
    assert!(matches!(
        app.world().resource::<AuthState>(),
        AuthState::SignedOut
    ));
    assert!(app.world().resource::<SignInError>().0.is_none());
}

#[test]
fn a_restore_that_fails_for_another_reason_is_shown() {
    let client = client();
    sign_in_once(&client);
    client.fail_next(Operation::Restore, "keyring locked");
    let mut app = logic_app(&client);

    assert!(run_until(&mut app, |w| w
        .resource::<SignInError>()
        .0
        .is_some()));
    assert!(matches!(
        app.world().resource::<AuthState>(),
        AuthState::SignedOut
    ));
}

#[test]
fn the_full_build_adds_the_views_the_scene_and_save_diagnostics() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    let buffer = photon_bevy::diagnostics_buffer::DiagnosticsBuffer::new(10);
    build(
        &mut app,
        handle(&client()),
        Some(buffer),
        CallDiagnosticsLines::default(),
    );

    assert!(app.is_plugin_added::<ChatLogicPlugin>());
    assert!(app.is_plugin_added::<ChatViewPlugin>());
    assert!(
        app.world()
            .contains_resource::<photon_bevy::ui::save_diagnostics::DiagnosticsDir>()
    );
}

#[test]
fn the_scene_has_one_camera_and_one_light() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.world_mut()
        .run_system_once(ensure_scene_camera)
        .unwrap();
    app.world_mut()
        .run_system_once(assembly::spawn_light)
        .unwrap();
    // A second camera request from another panel plugin must not add a second camera.
    app.world_mut()
        .run_system_once(ensure_scene_camera)
        .unwrap();

    let world = app.world_mut();
    assert_eq!(world.query::<&Camera3d>().iter(world).count(), 1);
    assert_eq!(world.query::<&DirectionalLight>().iter(world).count(), 1);
}

#[test]
fn without_a_secret_store_the_real_client_is_not_built() {
    let result = real_port_from(None, Some(std::env::temp_dir()), None);
    assert!(
        matches!(result, Err(SetupError::NoSecretStore)),
        "a missing secret store was not reported: {result:?}"
    );
}

/// Every view spawns its panels at start-up, so a bad bundle (two of one component) panics on
/// the first update. This runs start-up with the real plugin set, minus the window and the GPU.
#[test]
fn start_up_spawns_every_panel_without_panicking() {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: bevy::window::ExitCondition::DontExit,
                ..default()
            })
            .set(bevy::render::RenderPlugin {
                render_creation: bevy::render::settings::WgpuSettings {
                    backends: None,
                    ..default()
                }
                .into(),
                ..default()
            })
            .disable::<bevy::winit::WinitPlugin>(),
    );
    build(
        &mut app,
        handle(&client()),
        None,
        CallDiagnosticsLines::default(),
    );

    app.update();
    app.update();

    let world = app.world_mut();
    assert!(world.query::<&Node>().iter(world).count() > 0);
}
