//! Recording the running call's sound to a file on this computer (spec 021 B8).
//!
//! Everyone in the room is told in the chat first: nothing is recorded until the homeserver
//! took that message.

use photon_text::tr;
use std::sync::Arc;

use crate::Observable;
use crate::calls::{Call, Joined};
use crate::session::{BoxFuture, Session, SignedIn};

/// Where a recording stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Recording {
    #[default]
    Off,
    /// The room is being told.
    Starting,
    On,
    /// The file is whole, under this name.
    Saved {
        file: Arc<str>,
    },
    Failed(RecordingFailure),
}

/// Why there is no recording, or not all of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordingFailure {
    /// The room could not be told, so nothing was recorded.
    RoomNotTold,
    /// The file could not be made or written.
    File { reason: Arc<str> },
}

impl std::fmt::Display for RecordingFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RoomNotTold => f.write_str(
                tr!("The call is not recorded, as the room could not be told of it. Try again."),
            ),
            Self::File { reason } => write!(f, "{}", tr!("The recording stopped: {reason}", reason = reason)),
        }
    }
}

/// The recording of the running call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordingVm {
    /// This platform can record.
    pub offered: bool,
    pub recording: Recording,
}

impl RecordingVm {
    /// What the last recording came to, until it is put away.
    #[must_use]
    pub fn outcome(&self) -> Option<String> {
        match &self.recording {
            Recording::Off | Recording::Starting | Recording::On => None,
            Recording::Saved { file } => Some(tr!("The recording is in Downloads: {file}", file = file)),
            Recording::Failed(failure) => Some(failure.to_string()),
        }
    }
}

/// What the core offers for recording a call.
pub trait RecordingApi: Sized {
    fn recording(&self) -> &Observable<RecordingVm>;

    /// Tell the call's room that it is recorded, then record it until
    /// [`Self::stop_recording`] or the end of the call. Ignored while one runs.
    fn start_recording(&self, session: &Session<SignedIn>, call: &Call<Joined>) -> BoxFuture<()>;

    /// Finish the file, and tell the room that recording stopped.
    fn stop_recording(&self, session: &Session<SignedIn>, call: &Call<Joined>) -> BoxFuture<()>;

    /// Put away what the last recording came to.
    fn forget_recording(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(recording: Recording) -> Option<String> {
        let vm = RecordingVm {
            offered: true,
            recording,
        };
        vm.outcome()
    }

    #[test]
    fn what_a_recording_came_to_is_said_once_it_is_over() {
        assert_eq!(outcome(Recording::On), None);
        let saved = Recording::Saved {
            file: Arc::from("Call.ogg"),
        };
        assert_eq!(
            outcome(saved).as_deref(),
            Some("The recording is in Downloads: Call.ogg")
        );
        let full = RecordingFailure::File {
            reason: Arc::from("the disk is full"),
        };
        assert_eq!(
            outcome(Recording::Failed(full)).as_deref(),
            Some("The recording stopped: the disk is full")
        );
        assert!(outcome(Recording::Failed(RecordingFailure::RoomNotTold)).is_some());
    }
}
