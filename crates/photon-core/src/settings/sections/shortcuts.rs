//! The keyboard shortcuts page: what each shortcut is bound to, to read.
//!
//! The keys are written as the frontend's keymap has them, since that keymap is the one it
//! matches key presses with, so the page shows what really fires.

use photon_api::settings::{Page, PageInfo, Row};

use crate::keymap::{Keymap, sections};

/// The page's place in the list: last.
pub const PAGE: PageInfo = PageInfo {
    id: "shortcuts",
    title: "Keyboard shortcuts",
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
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| Row::value(row.description, row.description, row.keys))
        .collect()
}
