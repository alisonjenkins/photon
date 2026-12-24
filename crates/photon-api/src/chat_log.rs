//! Several messages of the open room as one text, to paste somewhere else.

use crate::ids::EventId;

/// Copying several messages.
pub trait ChatLogApi: Sized {
    /// The messages in `picked` that the open room still shows, oldest first, as plain text:
    /// each day on a line of its own, then a line for each message with its time and sender.
    fn chat_log(&self, picked: &[EventId]) -> String;
}
