//! Which pictures in messages are left out until they are asked for (backlog row B75).
//!
//! The Appearance page hides them all or none; one at a time can be shown or hidden against
//! that, until the app closes. A hidden picture is not fetched either.

use std::collections::HashSet;
use std::sync::Arc;

/// The menu line that hides one message's picture.
pub const HIDE: &str = "Hide picture";

/// The button in a hidden picture's place.
#[must_use]
pub fn show_label(name: &str) -> String {
    format!("Show {name}")
}

/// The pictures left out, by their row's id.
#[derive(Debug, Default)]
pub struct HiddenPictures {
    all: bool,
    /// The rows that go against `all`.
    others: HashSet<Arc<str>>,
}

impl HiddenPictures {
    /// Whether the picture of the row `row` is left out.
    #[must_use]
    pub fn hides(&self, row: &str) -> bool {
        self.all != self.others.contains(row)
    }

    /// Hide every picture, or none. A change forgets what was chosen one at a time.
    pub fn set_all(&mut self, all: bool) {
        if self.all != all {
            self.all = all;
            self.others.clear();
        }
    }

    /// Show the picture of `row` if it is hidden, else hide it.
    pub fn toggle(&mut self, row: Arc<str>) {
        if !self.others.remove(&row) {
            self.others.insert(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_picture_goes_against_the_rest_until_the_setting_changes() {
        let mut hidden = HiddenPictures::default();
        assert!(!hidden.hides("a"));
        hidden.toggle(Arc::from("a"));
        assert!(hidden.hides("a") && !hidden.hides("b"));
        hidden.set_all(false);
        assert!(hidden.hides("a"), "the same setting forgot it");
        hidden.set_all(true);
        assert!(hidden.hides("a") && hidden.hides("b"));
        hidden.toggle(Arc::from("b"));
        assert!(hidden.hides("a") && !hidden.hides("b"));
        hidden.toggle(Arc::from("b"));
        assert!(hidden.hides("b"));
    }
}
