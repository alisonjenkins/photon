//! Text drafts the core owns per field (spec 016, step 9).
//!
//! A GUI keeps its own widget for the caret and the selection. It sends every change as a
//! [`DraftEdit`] and reads the text back as a [`DraftVm`]. Passwords never become drafts.

use std::fmt;
use std::sync::Arc;

use crate::{DraftId, UserId};

/// A mention inside a draft: the bytes `start..end` of the text name `user`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionSpan {
    pub start: usize,
    pub end: usize,
    pub user: UserId,
}

/// One field's text and the mentions in it. Spans are sorted, never overlap, and lie on
/// character boundaries of `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftVm {
    pub text: Arc<str>,
    pub mentions: Arc<[MentionSpan]>,
}

impl Default for DraftVm {
    fn default() -> Self {
        Self {
            text: Arc::from(""),
            mentions: Arc::from([]),
        }
    }
}

/// One change to a draft. Offsets are bytes and must lie on character boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftEdit {
    /// Put `text` at `at`. Mentions after `at` move along; one that `at` falls inside is dropped.
    Insert { at: usize, text: String },
    /// Remove `start..end`. Mentions that touch the range are dropped; later ones move back.
    DeleteRange { start: usize, end: usize },
    /// Replace the whole text. Every mention is dropped.
    ReplaceAll(String),
    /// Mark a range of the existing text as a mention.
    Mention(MentionSpan),
}

/// Why an edit was refused. The draft is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftError {
    /// An offset is past the end of the text, or the range runs backwards or is empty.
    OutOfRange { len: usize },
    /// An offset is inside a character.
    NotCharBoundary,
    /// A mention would overlap one already in the draft.
    OverlapsMention,
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { len } => {
                write!(
                    f,
                    "the edit is outside the draft, which is {len} bytes long"
                )
            }
            Self::NotCharBoundary => f.write_str("the edit starts or ends inside a character"),
            Self::OverlapsMention => f.write_str("the mention overlaps another mention"),
        }
    }
}

impl std::error::Error for DraftError {}

/// What the core offers for drafts.
pub trait DraftsApi {
    /// The id of the composer draft of `room`, or of the thread under `thread_root` in it.
    /// The same arguments always give the same id.
    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId;

    /// The draft for `id`; empty when nothing was typed or it was cleared.
    fn draft(&self, id: &DraftId) -> DraftVm;

    /// Apply `edit` to the draft for `id` and return the draft as it is now.
    ///
    /// # Errors
    ///
    /// [`DraftError`] when the edit does not fit the text; the draft is unchanged.
    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError>;

    /// Forget the draft for `id`: after it is sent, or when its form closes.
    fn clear_draft(&self, id: &DraftId);
}
