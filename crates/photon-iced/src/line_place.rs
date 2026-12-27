//! Whether the "New messages" line is scrolled out of view above, which the pill shows.
//!
//! The line is looked for after every change and scroll, and is mostly where it was. Only when it
//! is not does the shell get a message, as every message builds the window again.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// Where the line is, as far as the view was told.
#[derive(Debug, Default)]
pub struct LinePlace {
    above: bool,
    /// The last answer of a look; `None` when the next one is to be told whatever it is.
    last: Arc<Mutex<Option<bool>>>,
}

impl LinePlace {
    /// Whether the line is out of view above.
    #[must_use]
    pub const fn is_above(&self) -> bool {
        self.above
    }

    /// The view was told where the line is.
    pub const fn show(&mut self, above: bool) {
        self.above = above;
    }

    /// The view goes to the line. An answer from before the jump may still be on its way, so the
    /// next look is told in any case.
    pub fn jumped(&mut self) {
        self.above = false;
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// For a look at where the line is: says whether the view is to be told.
    #[must_use]
    pub fn finder(&self) -> LineFinder {
        LineFinder(Arc::clone(&self.last))
    }
}

/// See [`LinePlace::finder`].
#[derive(Debug)]
pub struct LineFinder(Arc<Mutex<Option<bool>>>);

impl LineFinder {
    /// The line was found out of view `above`, or not: whether that is news.
    #[must_use]
    pub fn found(&self, above: bool) -> bool {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.replace(above) != Some(above)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_that_moved_is_news() {
        let line = LinePlace::default();
        assert!(line.finder().found(false), "the first answer");
        assert!(!line.finder().found(false));
        assert!(line.finder().found(true));
        assert!(!line.finder().found(true));
        assert!(line.finder().found(false), "back in view");
    }

    #[test]
    fn a_jump_hides_the_pill_and_an_answer_from_before_it_does_not_stay() {
        let mut line = LinePlace::default();
        assert!(line.finder().found(true));
        line.jumped();
        assert!(!line.is_above());
        // The message of the look before the jump comes after it.
        line.show(true);
        assert!(line.is_above());
        assert!(line.finder().found(true), "told again, though it is the same answer");
    }
}
