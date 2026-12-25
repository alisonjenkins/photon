//! Saving the last moments of the own screen share as a video (spec 021 B83).
//!
//! What goes out is kept in memory while the user shares, for as long as they picked in the
//! settings, and written to a file only when they ask.

use photon_text::tr;
use std::sync::Arc;
use std::time::Duration;

use crate::Observable;

/// Where the last clip stands. What came of it is shown for some seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ClipState {
    #[default]
    Idle,
    Saving,
    /// It is in the downloads folder under this name.
    Saved {
        file: Arc<str>,
    },
    Failed(ClipFailed),
}

/// Why there is no clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipFailed {
    /// The share sent nothing that could be kept yet.
    NothingYet,
    /// The file could not be written.
    Write,
}

impl std::fmt::Display for ClipFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NothingYet => tr!("Your share has sent nothing to save yet."),
            Self::Write => tr!("The clip could not be written to your Downloads."),
        })
    }
}

/// The clip that can be saved of the own share.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipVm {
    /// How much of the share is kept; `None` while nothing is.
    pub keeps: Option<Duration>,
    pub last: ClipState,
}

/// What the core offers for clips of the own share.
pub trait ShareClipApi: Sized {
    fn share_clip(&self) -> &Observable<ClipVm>;

    /// Save the last moments of the share to a file. Does nothing while none are kept.
    fn save_clip(&self);
}
