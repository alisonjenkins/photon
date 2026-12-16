//! Settings: what the user chose, kept between launches, and the pages of the settings screen
//! that show and change it.
//!
//! The framework knows no feature. Each feature brings its own pieces, in its own files:
//!
//! - **What it keeps**: a resource implementing [`Setting`], registered with
//!   [`AppSettingsExt::register_setting`]. It is read from its own file when the app starts and
//!   written back whenever the resource changes ([`store`]). Readers watch the resource like
//!   any other (`Res<T>` and `is_changed`), so a change takes effect the frame it is made.
//! - **Its page**: the core keeps every page and hands them to the GUI's settings view
//!   ([`sync`]).
//! - **Its edits**: the screen turns a click or a key on a row into a [`SettingEdited`]
//!   message naming the page and row. The feature reads those for its page and updates its
//!   resource; the row follows from that.
//!
//! The screen itself is [`crate::ui::settings`]. The first pages are in [`sections`].

pub mod mirror;
pub mod pages;
pub mod sections;
pub mod store;
pub mod sync;

use bevy::prelude::*;

pub use mirror::Mirror;
pub use pages::{Control, Edit, Page, PageInfo, Row, RowAction, SettingEdited};
pub use store::{Setting, SettingsDir, SettingsError};

/// The settings framework's logic: the page list and the edit messages. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsDir>()
            .add_message::<SettingEdited>()
            .add_plugins(sync::CoreSettingsPlugin);
    }
}

/// Registering settings and pages on an [`App`].
pub trait AppSettingsExt {
    /// Keep `T` between launches: read it from its file before start-up and write it back
    /// whenever it changes. Also adds `T` as a resource, at its default until read.
    fn register_setting<T: store::ResourceSetting>(&mut self) -> &mut Self;
}

impl AppSettingsExt for App {
    fn register_setting<T: store::ResourceSetting>(&mut self) -> &mut Self {
        self.init_resource::<SettingsDir>()
            .init_resource::<T>()
            .add_systems(PreStartup, store::load::<T>)
            .add_systems(Last, store::save::<T>)
    }
}
