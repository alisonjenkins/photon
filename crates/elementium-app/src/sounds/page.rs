//! The sounds page: which sound effects play, and how loud.

use bevy::prelude::*;
use photon_core::settings::sections::sounds::SoundPrefs as Prefs;
pub use photon_core::settings::sections::sounds::{PAGE, TEST_ACTION, TEST_ROW, TEST_SOUND, rows};
use photon_core::settings::{Applied, SettingsPage};

use super::PlaySound;
use crate::settings::{AppSettingsExt, Edit, Mirror, SettingEdited, SettingsPages, publish_rows};

/// What the sounds page keeps, as a Bevy resource.
pub type SoundPrefs = Mirror<Prefs>;

/// The sounds page. Added by [`super::SoundsPlugin`].
#[derive(Debug, Default, Clone, Copy)]
pub struct SoundsPagePlugin;

impl Plugin for SoundsPagePlugin {
    fn build(&self, app: &mut App) {
        app.register_setting::<SoundPrefs>()
            .add_settings_page(PAGE)
            .add_message::<PlaySound>()
            .add_systems(Update, (act, publish).chain());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn publish(prefs: Res<SoundPrefs>, mut pages: ResMut<SettingsPages>) {
    if prefs.is_changed() || pages.is_added() {
        publish_rows(&mut pages, PAGE.id, rows(prefs.0));
    }
}

fn act(
    mut edits: MessageReader<SettingEdited>,
    mut prefs: ResMut<SoundPrefs>,
    mut sounds: MessageWriter<PlaySound>,
) {
    for edit in edits.read().filter(|edit| edit.page == PAGE.id) {
        if (edit.row, &edit.edit) == (TEST_ROW, &Edit::Action(TEST_ACTION)) {
            sounds.write(PlaySound(TEST_SOUND));
            continue;
        }
        let mut next = prefs.0;
        if next.apply(edit.row, &edit.edit) == Applied::Changed {
            prefs.set_if_neq(Mirror(next));
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((crate::settings::SettingsPlugin, SoundsPagePlugin));
        app.update();
        app
    }

    fn edit(app: &mut App, row: &'static str, edit: Edit) {
        app.world_mut().write_message(SettingEdited {
            page: PAGE.id,
            row,
            edit,
        });
        app.update();
    }

    #[test]
    fn edits_change_the_prefs_and_the_page_shows_them() {
        let mut app = app();
        edit(&mut app, "calls", Edit::Toggle(false));
        edit(&mut app, "volume", Edit::Number(30));
        let prefs = *app.world().resource::<SoundPrefs>();
        assert_eq!(
            prefs,
            Mirror(Prefs {
                calls: false,
                volume: 30,
                ..Prefs::default()
            })
        );
        let page = app
            .world()
            .resource::<SettingsPages>()
            .page(PAGE.id)
            .cloned();
        assert_eq!(page.map(|page| page.rows), Some(rows(prefs.0)));
    }

    #[test]
    fn the_play_button_asks_for_a_sound() {
        let mut app = app();
        edit(&mut app, "enabled", Edit::Action("test"));
        let sounds = app.world().resource::<Messages<PlaySound>>();
        let mut cursor = sounds.get_cursor();
        assert_eq!(
            cursor.read(sounds).copied().collect::<Vec<_>>(),
            [PlaySound(TEST_SOUND)]
        );
    }
}
