//! The settings screen and the core: the core's pages go to the GUI's [`SettingsView`], and
//! the user's changes go back through [`SettingsApi::edit_setting`].

use bevy::prelude::*;
use photon_api::Frontend;
use photon_api::frontend::SettingsView;
use photon_api::settings::SettingsApi;

use super::SettingEdited;
use crate::client_bridge::ClientHandle;
use crate::frontend::BevyFrontend;

/// Shows the core's pages and sends the screen's edits to the core. Added by
/// [`super::SettingsPlugin`]; does nothing without a [`ClientHandle`].
#[derive(Debug, Default, Clone, Copy)]
pub struct CoreSettingsPlugin;

impl Plugin for CoreSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BevyFrontend>()
            .add_systems(Update, (edit, show).chain());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show(
    client: Option<Res<ClientHandle>>,
    mut gui: ResMut<BevyFrontend>,
    mut seen: Local<Option<u64>>,
) {
    let Some(client) = client else {
        return;
    };
    let settings = client.core().settings();
    let version = settings.version();
    if *seen == Some(version) {
        return;
    }
    *seen = Some(version);
    tracing::debug!(version, "settings shown");
    gui.settings().show_settings(&settings.snapshot());
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn edit(client: Option<Res<ClientHandle>>, mut edits: MessageReader<SettingEdited>) {
    let Some(client) = client else {
        edits.clear();
        return;
    };
    for edit in edits.read() {
        if let Err(error) = client
            .core()
            .edit_setting(edit.page, edit.row, edit.edit.clone())
        {
            tracing::warn!(
                page = edit.page,
                row = edit.row,
                ?error,
                "settings edit not applied"
            );
        }
    }
}

#[cfg(all(test, feature = "fake"))]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::Arc;

    use elementium_client::fake::FakeClient;
    use photon_api::settings::{Control, Edit};
    use photon_core::FakePort;

    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(super::super::SettingsPlugin)
            .insert_resource(ClientHandle::new(Arc::new(
                FakePort::new(FakeClient::new()),
            )));
        app.update();
        app
    }

    fn desktop_toggle(app: &App) -> Option<Control> {
        app.world()
            .resource::<BevyFrontend>()
            .shown_settings()
            .pages()
            .iter()
            .find(|page| page.info.id == "notifications")?
            .rows
            .iter()
            .find(|row| row.id == "desktop")
            .map(|row| row.control.clone())
    }

    #[test]
    fn the_gui_shows_the_cores_pages_and_an_edit_reaches_the_core() {
        let mut app = app();
        assert_eq!(desktop_toggle(&app), Some(Control::Toggle(true)));

        app.world_mut().write_message(SettingEdited {
            page: "notifications",
            row: "desktop",
            edit: Edit::Toggle(false),
        });
        app.update();

        assert_eq!(
            desktop_toggle(&app),
            Some(Control::Toggle(false)),
            "the edit and the page it changed land in the same frame"
        );
    }
}
