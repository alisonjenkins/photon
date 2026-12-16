//! The app's side of the core's settings pages.
//!
//! The core builds every page. Each plugin here, in its own file, gives the core what only
//! the app knows for one page (the keymap, the telemetry endpoint) or does what the core asks
//! of the app when a row is used (open a panel, apply a choice).

pub mod account;
pub mod calls;
pub mod shortcuts;
pub mod telemetry;

use bevy::prelude::*;

/// The app's side of every page in this folder.
#[derive(Debug, Default, Clone, Copy)]
pub struct SettingsSectionsPlugin;

impl Plugin for SettingsSectionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            account::AccountPagePlugin,
            calls::CallsPagePlugin,
            telemetry::TelemetryPagePlugin,
            shortcuts::ShortcutsPagePlugin,
        ));
    }
}
