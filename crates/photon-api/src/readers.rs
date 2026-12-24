//! Who has read up to a message.

use std::sync::Arc;

use crate::ids::UserId;

/// The most readers a row draws; the rest are a number.
pub const SHOWN_READERS: usize = 5;

/// The readers of a row, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadersRow {
    /// The latest to read it first, at most [`SHOWN_READERS`].
    pub shown: Arc<[ReaderFace]>,
    /// How many more there are.
    pub more: usize,
    /// All of it in words: "Read by Bob, Carol and 3 others".
    pub label: Arc<str>,
}

/// One reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderFace {
    pub user: UserId,
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
}
