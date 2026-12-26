//! The pictures in messages that were hidden one at a time (backlog row B75).
//!
//! They stay hidden until they are asked for, or the app closes. Which pictures start out covered
//! is the core's ([`photon_api::show_media`]). Neither kind is fetched.

use photon_text::tr;
use std::collections::HashSet;
use std::sync::Arc;

/// The menu line that hides one message's picture.
pub const HIDE: &str = "Hide picture";

/// The button in a covered picture's place.
#[must_use]
pub fn show_label(name: &str) -> String {
    tr!("Show {name}", name = name)
}

/// The pictures hidden, by their row's id.
#[derive(Debug, Default)]
pub struct HiddenPictures {
    rows: HashSet<Arc<str>>,
}

impl HiddenPictures {
    /// Whether the picture of the row `row` is hidden.
    #[must_use]
    pub fn hides(&self, row: &str) -> bool {
        self.rows.contains(row)
    }

    pub fn hide(&mut self, row: Arc<str>) {
        self.rows.insert(row);
    }

    pub fn show(&mut self, row: &str) {
        self.rows.remove(row);
    }
}
