//! Reading a message aloud with the computer's own voice.

use photon_text::tr;
use std::fmt;

use crate::EventId;
use crate::Observable;

/// Why a message was not read aloud. The `Display` text is what the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadAloudFailure {
    /// The computer has no speech service.
    NoService,
    Failed,
}

impl fmt::Display for ReadAloudFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoService => {
                tr!("Reading aloud needs Speech Dispatcher, which was not found on this computer.")
            }
            Self::Failed => tr!("The message could not be read aloud. The log has details."),
        })
    }
}

impl std::error::Error for ReadAloudFailure {}

/// What is being read aloud.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadAloudVm {
    /// This GUI's platform can read aloud, so it may be offered.
    pub offered: bool,
    /// The message being read.
    pub reading: Option<EventId>,
    /// Why the last one was not read, until it is put away.
    pub failure: Option<ReadAloudFailure>,
}

/// The window with the keyboard, among those that show messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InFront {
    /// The main window: the open thread, or else the open room.
    Main,
    /// The window of a room of its own.
    Room,
    /// The window of a thread of its own.
    Thread,
}

/// Reading messages aloud, one at a time.
pub trait ReadAloudApi: Sized {
    /// What is being read.
    fn read_aloud(&self) -> &Observable<ReadAloudVm>;

    /// Read `event`, a message on show in the timeline or the open thread, in place of the one
    /// being read: who wrote it, then what they wrote.
    fn read_message(&self, event: &EventId);

    /// What others said since the last call in what the window in `front` shows, for a screen
    /// reader: who wrote it and what, or only how many they are when they are many. A room or
    /// thread just opened has nothing, and what is new in the other windows is passed over.
    fn newly_said(&self, front: Option<InFront>) -> Vec<String>;

    /// Stop reading, and put a failure away.
    fn stop_reading(&self);
}
