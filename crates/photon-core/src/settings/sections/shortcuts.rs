//! The keyboard shortcuts page: what each shortcut is bound to, to read.
//!
//! The keys are written as the core's keymap has them, the one every frontend matches key
//! presses with, so the page shows what really fires.

use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;

use crate::keymap::{Keymap, sections};

/// The page's place in the list: last.
pub const PAGE: PageInfo = PageInfo {
    id: "shortcuts",
    title: "Keyboard shortcuts",
    group: PageGroup::App,
    order: 90,
};

/// The page for `keymap`.
#[must_use]
pub fn page(keymap: &Keymap) -> Page {
    Page {
        info: PAGE,
        rows: rows(keymap),
    }
}

/// The rows: one per bound shortcut, then the keys that act in one place, as the shortcuts
/// card lists them. A row's id is its description, which is unique across the keymap.
#[must_use]
pub fn rows(keymap: &Keymap) -> Vec<Row> {
    sections(keymap)
        .iter()
        .flat_map(|section| section.rows.iter())
        .map(|row| Row::value(row.description, row.description, row.keys.clone()))
        .collect()
}
