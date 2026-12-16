//! Settings: the pages of the settings screen, which the core keeps.
//!
//! - **The pages**: photon-core owns every page, what its rows show and where each value is
//!   kept ([`store`] is the platform storage it writes to). It hands them to the GUI's
//!   settings view, and [`sync`] shows them on [`crate::frontend::BevyFrontend`].
//! - **The edits**: the screen turns a click or a key on a row into a [`SettingEdited`]
//!   message naming the page and row, and [`sync`] sends it to the core. The row follows
//!   from the core's next pages.
//!
//! The screen itself is [`crate::ui::settings`]. What only the app can give or do for a page
//! lives in [`sections`].

pub mod pages;
pub mod sections;
pub mod store;
pub mod sync;

use bevy::prelude::*;

pub use pages::{Control, Edit, Page, PageInfo, Row, RowAction, SettingEdited};
pub use store::SettingsDir;

/// The settings screen's link to the core: its pages in, the user's edits out. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsDir>()
            .add_message::<SettingEdited>()
            .add_plugins(sync::CoreSettingsPlugin);
    }
}
