//! The notifications page: whether new messages show desktop notifications.

use bevy::prelude::*;
use photon_core::settings::sections::notifications::NotificationPrefs as Prefs;
pub use photon_core::settings::sections::notifications::{PAGE, rows};
use photon_core::settings::{Applied, SettingsPage};

use crate::settings::{AppSettingsExt, Mirror, SettingEdited, SettingsPages, publish_rows};

/// What the notifications page keeps, as a Bevy resource.
pub type NotificationPrefs = Mirror<Prefs>;

/// The notifications page.
#[derive(Debug, Default, Clone, Copy)]
pub struct NotificationsPagePlugin;

impl Plugin for NotificationsPagePlugin {
    fn build(&self, app: &mut App) {
        app.register_setting::<NotificationPrefs>()
            .add_settings_page(PAGE)
            .add_systems(Update, (act, publish).chain());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn publish(prefs: Res<NotificationPrefs>, mut pages: ResMut<SettingsPages>) {
    if prefs.is_changed() || pages.is_added() {
        publish_rows(&mut pages, PAGE.id, rows(prefs.0));
    }
}

fn act(mut edits: MessageReader<SettingEdited>, mut prefs: ResMut<NotificationPrefs>) {
    for edit in edits.read().filter(|edit| edit.page == PAGE.id) {
        let mut next = prefs.0;
        if next.apply(edit.row, &edit.edit) == Applied::Changed {
            prefs.set_if_neq(Mirror(next));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::settings::{Edit, SettingEdited};

    use super::*;

    #[test]
    fn turning_desktop_notifications_off_keeps_it_off() {
        let mut app = App::new();
        app.add_plugins((crate::settings::SettingsPlugin, NotificationsPagePlugin));
        app.update();
        assert!(app.world().resource::<NotificationPrefs>().desktop);
        app.world_mut().write_message(SettingEdited {
            page: PAGE.id,
            row: "desktop",
            edit: Edit::Toggle(false),
        });
        app.update();
        assert!(!app.world().resource::<NotificationPrefs>().desktop);
        let page = app
            .world()
            .resource::<SettingsPages>()
            .page(PAGE.id)
            .cloned();
        assert_eq!(
            page.map(|page| page.rows),
            Some(rows(Prefs { desktop: false }))
        );
    }
}
