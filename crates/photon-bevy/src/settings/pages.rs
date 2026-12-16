//! The settings screen's pages as data: what each row shows and how it can be changed.
//!
//! The core keeps every page and hands them to the GUI's settings view. The screen draws them
//! and turns the user's clicks and keys into [`SettingEdited`] messages, which go to the core.

use bevy::prelude::*;

pub use photon_api::settings::{Control, Edit, Page, PageInfo, Row, RowAction};

/// The user changed row `row` of page `page`.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SettingEdited {
    pub page: &'static str,
    pub row: &'static str,
    pub edit: Edit,
}
