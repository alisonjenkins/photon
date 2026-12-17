//! A network change, headless, against the fakes: the plugin forwards it to the core once it has
//! settled, which restarts sync. What the core does with it (and the call) is tested in
//! `photon-core/tests/network.rs`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use elementium_client::fake::FakeClient;
use elementium_platform::fake::FakeNetworkWatch;
use photon_bevy::client_bridge::{ClientHandle, SessionControl, SessionShown};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::network::{NetworkChanges, NetworkPlugin, SETTLE};
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const TICK: Duration = Duration::from_millis(250);

fn app(client: &FakeClient, watch: &FakeNetworkWatch) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client.clone()))))
        .insert_resource(TimeUpdateStrategy::ManualDuration(TICK))
        .init_resource::<ButtonInput<KeyCode>>();
    NetworkPlugin::install(&mut app, Some(Box::new(watch.clone())));
    app
}

fn sign_in(app: &mut App) {
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(app, |w| w
        .resource::<SessionShown>()
        .is_signed_in()));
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

fn run_for(app: &mut App, updates: u32) {
    for _ in 0..updates {
        app.update();
    }
}

/// Frames covering the settle time, with one to spare.
fn settle_frames() -> u32 {
    u32::try_from(SETTLE.as_millis() / TICK.as_millis()).unwrap() + 2
}

#[test]
fn the_plugin_keeps_the_watch_running() {
    let watch = FakeNetworkWatch::default();
    let _app = app(&FakeClient::new().with_account(USER, PASSWORD), &watch);
    assert_eq!(watch.watching(), 1);
}

#[test]
fn a_change_restarts_sync_once_settled() {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    let watch = FakeNetworkWatch::default();
    let mut app = app(&client, &watch);
    sign_in(&mut app);
    run_for(&mut app, 2);
    assert_eq!(client.sync_restarts(), 0);

    watch.change();
    run_for(&mut app, 1);
    // Not yet: the network may still be moving.
    assert_eq!(client.sync_restarts(), 0);

    assert!(run_until(&mut app, |_| client.sync_restarts() == 1));
}

#[test]
fn signed_out_there_is_no_sync_to_restart() {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    let watch = FakeNetworkWatch::default();
    let mut app = app(&client, &watch);
    run_for(&mut app, 2);

    watch.change();
    run_for(&mut app, settle_frames() * 2);
    assert_eq!(app.world().resource::<NetworkChanges>().acted, 1);
    assert_eq!(client.sync_restarts(), 0);
}

#[test]
fn a_refused_watch_leaves_the_app_running_without_one() {
    let watch = FakeNetworkWatch::default();
    watch.refuse();
    let mut app = app(&FakeClient::new().with_account(USER, PASSWORD), &watch);
    run_for(&mut app, 3);
    assert_eq!(watch.watching(), 0);
    assert_eq!(app.world().resource::<NetworkChanges>().acted, 0);
}
