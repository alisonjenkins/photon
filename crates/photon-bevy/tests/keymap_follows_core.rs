//! The app's keymap is the core's: a rebind in the core reaches the chords the app matches key
//! presses with and the shortcuts card, with no keymap of the app's own. The keymap's rules are
//! the core's, tested in `photon-core`'s `keymap_api`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::sync::Arc;

use bevy::prelude::*;
use elementium_client::fake::FakeClient;
use photon_api::keymap::{Action, Key, KeyChord, KeymapApi};
use photon_bevy::client_bridge::ClientHandle;
use photon_bevy::client_port::FakePort;
use photon_bevy::ui::keymap::{Keymap, KeymapPlugin};

#[test]
fn a_rebind_in_the_core_reaches_the_apps_keymap_and_card() {
    let handle = ClientHandle::new(Arc::new(FakePort::new(FakeClient::new())));
    let core = Arc::clone(handle.core());
    let mut app = App::new();
    app.add_plugins(KeymapPlugin).insert_resource(handle);
    app.update();
    assert_eq!(
        app.world()
            .resource::<Keymap>()
            .chord(Action::QuickSwitcher),
        Some(KeyChord::ctrl(Key::K))
    );

    core.rebind(Action::QuickSwitcher, Some(KeyChord::ctrl(Key::P)))
        .expect("Ctrl+P is free");
    app.update();

    let keymap = app.world().resource::<Keymap>();
    assert_eq!(
        keymap.bound_to(KeyChord::ctrl(Key::P)),
        Some(Action::QuickSwitcher)
    );
    assert!(
        keymap
            .help
            .iter()
            .flat_map(|section| section.rows.iter())
            .any(|row| row.keys.ends_with('P') && row.description == "Find a room")
    );
}
