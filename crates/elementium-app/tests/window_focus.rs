//! The bridge tells the core when the user can or cannot see the app, from the windows'
//! focus: the core moves the "New messages" line on it.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::sync::Arc;

use bevy::prelude::*;
use elementium_app::client_bridge::{ClientBridgePlugin, ClientHandle};
use elementium_app::client_port::FakePort;
use elementium_app::runtime::RuntimePlugin;
use elementium_client::fake::FakeClient;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ClientBridgePlugin))
        .insert_resource(ClientHandle::new(Arc::new(
            FakePort::new(FakeClient::new()),
        )));
    app
}

fn core_sees_focus(app: &App) -> bool {
    app.world()
        .resource::<ClientHandle>()
        .core()
        .timeline_service()
        .focused()
}

#[test]
fn a_window_losing_and_regaining_focus_reaches_the_core() {
    let mut app = app();
    let window = app.world_mut().spawn(Window::default()).id();
    app.update();
    assert!(core_sees_focus(&app), "a focused window is seen");

    app.world_mut()
        .get_mut::<Window>(window)
        .expect("window")
        .focused = false;
    app.update();
    assert!(!core_sees_focus(&app), "the app went to the background");

    app.world_mut()
        .get_mut::<Window>(window)
        .expect("window")
        .focused = true;
    app.update();
    assert!(core_sees_focus(&app), "the app came back");
}

#[test]
fn no_window_counts_as_seen() {
    let mut app = app();
    app.update();
    assert!(core_sees_focus(&app));
}
