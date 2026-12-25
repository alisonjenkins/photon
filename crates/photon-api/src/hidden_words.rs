//! Hiding what other people write when it has a word the user chose to hide.
//!
//! The words are chosen on the privacy page. A hidden message keeps its place in the timeline and
//! in threads, with [`COVER`] for its words, and
//! [`MessageActs::uncover`](crate::timeline::MessageActs::uncover) says it can be shown.

use crate::ids::EventId;

/// What stands in place of a message that is hidden.
pub const COVER: &str = "Hidden, as it has a word you chose to hide.";

/// What stands in place of a quote that is hidden.
pub const COVERED_QUOTE: &str = "A message with a word you chose to hide";

/// Showing hidden messages one at a time.
pub trait HiddenWordsApi {
    /// Show the message `event`, and what it answers, until the app closes.
    fn uncover(&self, event: &EventId);
}
