//! Sign-in, single sign-on and restore reach the core by direct calls through `SessionControl`:
//! no request message sits between the panel and the core. Headless, over the client fake.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use elementium_client::fake::{FakeClient, Operation};
use photon_api::session::{SessionApi, SessionFailure, SessionState};
use photon_bevy::client_bridge::{AuthState, ClientHandle, SessionControl, SignInError};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn, SsoSignIn};
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";

fn client() -> FakeClient {
    FakeClient::new().with_account(USER, PASSWORD)
}

fn app_over(client: &FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))));
    app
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

/// Ask until `done` holds. The core publishes a failure just before its future hands the session
/// token back, so a request made the moment the failure shows can find the token still out and is
/// dropped; asking again on the next frame lands.
fn ask_until(
    app: &mut App,
    ask: impl Fn(&mut SessionControl<'_>),
    done: impl Fn(&World) -> bool,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        SessionControl::apply(app.world_mut(), &ask).expect("the bridge resources");
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// Make the core fail a sign-in and show the failure, with the session token still out: the
/// failure is published before the bridge hands the token back, and only the `Update` schedule
/// runs, so the completion that returns it waits for the next full frame.
fn failed_with_the_token_out(app: &mut App, core: &impl Fn() -> SessionState) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(core(), SessionState::Failed(_)) {
        assert!(Instant::now() < deadline, "the core publishes the failure");
        std::thread::sleep(Duration::from_millis(2));
    }
    app.world_mut().run_schedule(Update);
    assert!(
        app.world().resource::<SignInError>().0.is_some(),
        "the failure is shown"
    );
}

fn signed_in(world: &World) -> bool {
    matches!(world.resource::<AuthState>(), AuthState::SignedIn(_))
}

fn password(user: &str, password: &str) -> PasswordSignIn {
    PasswordSignIn {
        homeserver: "https://example.org".to_owned(),
        username: user.to_owned(),
        password: Password::new(password.to_owned()),
    }
}

fn signed_in_as(app: &App, user: &str) -> bool {
    matches!(app.world().resource::<AuthState>(), AuthState::SignedIn(info) if info.user_id == user)
}

#[test]
fn a_password_sign_in_through_the_control_signs_in() {
    let mut app = app_over(&client());

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, PASSWORD));
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<AuthState>(),
        AuthState::SignedIn(_)
    )));
    assert!(signed_in_as(&app, USER));
}

#[test]
fn a_refused_password_is_shown_and_the_next_try_signs_in() {
    let mut app = app_over(&client());

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, "wrong"));
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<SignInError>()
        .0
        .is_some()));
    assert!(matches!(
        app.world().resource::<AuthState>(),
        AuthState::SignedOut
    ));

    assert!(ask_until(
        &mut app,
        |control| control.sign_in_password(password(USER, PASSWORD)),
        signed_in
    ));
    assert!(signed_in_as(&app, USER));
}

#[test]
fn a_second_sign_in_while_one_runs_is_dropped() {
    let client = client();
    let mut app = app_over(&client);

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, PASSWORD));
        control.sign_in_password(password(USER, "wrong"));
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<AuthState>(),
        AuthState::SignedIn(_)
    )));
    assert!(app.world().resource::<SignInError>().0.is_none());
}

#[test]
fn a_single_sign_on_through_the_control_signs_in() {
    let mut app = app_over(&client());

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_sso(SsoSignIn {
            homeserver: "https://example.org".to_owned(),
        });
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<AuthState>(),
        AuthState::SignedIn(_)
    )));
    assert!(matches!(
        app.world().resource::<AuthState>(),
        AuthState::SignedIn(info) if info.user_id.ends_with(":example.org")
    ));
}

#[test]
fn a_failed_single_sign_on_is_shown_and_can_be_pressed_again() {
    let client = client();
    client.fail_next(Operation::SignInOauth, "browser closed");
    let mut app = app_over(&client);
    let press = |control: &mut SessionControl<'_>| {
        control.sign_in_sso(SsoSignIn {
            homeserver: "https://example.org".to_owned(),
        });
    };

    SessionControl::apply(app.world_mut(), press).expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<SignInError>()
        .0
        .is_some()));

    assert!(ask_until(&mut app, press, signed_in));
}

#[test]
fn restoring_with_nothing_saved_says_so_but_the_start_up_restore_stays_quiet() {
    let mut app = app_over(&client());
    SessionControl::apply(app.world_mut(), |control| {
        control.restore_at_start();
    })
    .expect("the bridge resources");
    for _ in 0..20 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(app.world().resource::<SignInError>().0.is_none());

    SessionControl::apply(app.world_mut(), |control| {
        control.restore();
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| w
        .resource::<SignInError>()
        .0
        .is_some()));
    assert!(matches!(
        app.world().resource::<SignInError>().0,
        Some(SessionFailure::NoSavedSession)
    ));
}

#[test]
fn restoring_a_saved_session_through_the_control_signs_in() {
    let client = client();
    bevy::tasks::block_on(client.sign_in_with_password(USER, PASSWORD)).expect("sign in");
    let mut app = app_over(&client);

    SessionControl::apply(app.world_mut(), |control| {
        control.restore();
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<AuthState>(),
        AuthState::SignedIn(_)
    )));
    assert!(signed_in_as(&app, USER));
}

fn core_state(app: &App) -> impl Fn() -> SessionState + use<> {
    let handle = app.world().resource::<ClientHandle>().clone();
    move || handle.core().session().snapshot().state.clone()
}

#[test]
fn a_sign_in_asked_the_frame_the_failure_shows_is_not_dropped() {
    let mut app = app_over(&client());
    let core = core_state(&app);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, "wrong"));
    })
    .expect("the bridge resources");
    failed_with_the_token_out(&mut app, &core);

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, PASSWORD));
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, signed_in));
    assert!(signed_in_as(&app, USER));
}

#[test]
fn of_two_requests_held_for_the_token_the_later_one_wins() {
    let mut app = app_over(&client());
    let core = core_state(&app);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, "wrong"));
    })
    .expect("the bridge resources");
    failed_with_the_token_out(&mut app, &core);

    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, "also wrong"));
        control.sign_in_password(password(USER, PASSWORD));
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, signed_in));
    assert!(signed_in_as(&app, USER));
}

#[test]
fn a_restore_asked_the_frame_the_failure_shows_is_not_dropped() {
    let mut app = app_over(&client());
    let core = core_state(&app);
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(password(USER, "wrong"));
    })
    .expect("the bridge resources");
    failed_with_the_token_out(&mut app, &core);
    app.world_mut().resource_mut::<SignInError>().0 = None;

    SessionControl::apply(app.world_mut(), |control| {
        control.restore();
    })
    .expect("the bridge resources");

    assert!(run_until(&mut app, |w| matches!(
        w.resource::<SignInError>().0,
        Some(SessionFailure::NoSavedSession)
    )));
}
