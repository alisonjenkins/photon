//! The pages the core already owns, shown on the screen this app still draws from
//! [`SettingsPages`], until the screen reads [`SettingsApi::settings`] itself.
//!
//! Each frame the core's pages changed, their rows are copied into [`SettingsPages`]; an edit
//! to one of them goes to [`SettingsApi::edit_setting`]. Pages this app keeps are untouched.

use bevy::prelude::*;
use photon_api::settings::SettingsApi;

use super::{SettingEdited, SettingsPages, publish_rows};
use crate::client_bridge::ClientHandle;

/// Copies the core's pages into [`SettingsPages`] and sends their edits back to the core.
/// Added by [`super::SettingsPlugin`]; does nothing without a [`ClientHandle`].
#[derive(Debug, Default, Clone, Copy)]
pub struct CorePagesPlugin;

impl Plugin for CorePagesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (edit, publish).chain());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn publish(
    client: Option<Res<ClientHandle>>,
    mut pages: ResMut<SettingsPages>,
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
    for page in settings.snapshot().pages.iter() {
        if pages.page(page.info.id).is_none() {
            pages.add(page.info);
        }
        publish_rows(&mut pages, page.info.id, page.rows.clone());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn edit(client: Option<Res<ClientHandle>>, mut edits: MessageReader<SettingEdited>) {
    let Some(client) = client else {
        edits.clear();
        return;
    };
    let core = client.core();
    let owned = core.settings().snapshot();
    for edit in edits.read() {
        if !owned.pages.iter().any(|page| page.info.id == edit.page) {
            continue;
        }
        if let Err(error) = core.edit_setting(edit.page, edit.row, edit.edit.clone()) {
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
            .resource::<SettingsPages>()
            .page("notifications")?
            .rows
            .iter()
            .find(|row| row.id == "desktop")
            .map(|row| row.control.clone())
    }

    #[test]
    fn the_cores_pages_show_and_an_edit_to_one_reaches_the_core() {
        let mut app = app();
        assert_eq!(desktop_toggle(&app), Some(Control::Toggle(true)));

        app.world_mut().write_message(SettingEdited {
            page: "notifications",
            row: "desktop",
            edit: Edit::Toggle(false),
        });
        app.update();
        app.update();

        assert_eq!(desktop_toggle(&app), Some(Control::Toggle(false)));
        let core = app.world().resource::<ClientHandle>().core().clone();
        let page = core
            .settings()
            .snapshot()
            .pages
            .iter()
            .find(|page| page.info.id == "notifications")
            .cloned()
            .expect("the core keeps the notifications page");
        assert!(
            page.rows
                .iter()
                .any(|row| row.control == Control::Toggle(false))
        );
    }
}
