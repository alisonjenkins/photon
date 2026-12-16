//! Shows the app's [`Keymap`] on the core's keyboard shortcuts page.
//!
//! The core builds the page. The app keeps the keymap it matches key presses with, and passes
//! that same keymap to the core, so the page shows the keys that really fire.

use bevy::prelude::*;

use crate::client_bridge::ClientHandle;
use crate::ui::keymap::Keymap;

/// Tells the core what the [`Keymap`] binds.
#[derive(Debug, Default, Clone, Copy)]
pub struct ShortcutsPagePlugin;

impl Plugin for ShortcutsPagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Keymap>().add_systems(Update, tell_core);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn tell_core(keymap: Res<Keymap>, client: Option<Res<ClientHandle>>) {
    let Some(client) = client else {
        return;
    };
    if keymap.is_changed() || client.is_added() {
        client.core().show_keymap(&keymap);
    }
}

#[cfg(all(test, feature = "fake"))]
mod tests {
    use std::sync::Arc;

    use elementium_client::fake::FakeClient;
    use photon_core::FakePort;

    use super::*;
    use crate::frontend::BevyFrontend;
    use crate::settings::{Control, SettingsPlugin};
    use crate::ui::keymap::{Chord, Key, ModifierStyle, Shortcut};

    fn keys_for_settings(app: &App) -> Option<Control> {
        app.world()
            .resource::<BevyFrontend>()
            .shown_settings()
            .page("shortcuts")
            .and_then(|page| page.rows.iter().find(|row| row.id == "Settings"))
            .map(|row| row.control.clone())
    }

    #[test]
    fn the_page_shows_the_keys_of_the_keymap_the_app_matches_with() {
        let mut app = App::new();
        app.insert_resource(Keymap::with_style(ModifierStyle::Pc))
            .add_plugins((SettingsPlugin, ShortcutsPagePlugin))
            .insert_resource(ClientHandle::new(Arc::new(
                FakePort::new(FakeClient::new()),
            )));
        app.update();
        app.update();
        assert_eq!(
            keys_for_settings(&app),
            Some(Control::Value("Ctrl+,".to_owned()))
        );

        app.world_mut()
            .resource_mut::<Keymap>()
            .rebind(Shortcut::OpenSettings, Some(Chord::ctrl(Key::P)))
            .ok();
        app.update();
        app.update();

        assert_eq!(
            keys_for_settings(&app),
            Some(Control::Value("Ctrl+P".to_owned()))
        );
    }
}
