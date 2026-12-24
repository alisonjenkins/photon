//! Recording a voice message to send (spec 021 M6).
//!
//! One recording is held at a time, for the composer it was started in. It stops, and is
//! kept, when another room opens.

use std::sync::Arc;
use std::time::Duration;

use crate::ids::DraftId;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::strings::MessageId;

/// How a recording is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingState {
    /// The microphone is being opened.
    Starting,
    Recording,
    /// It is over, and waits to be sent or discarded.
    Stopped,
    Sending,
    /// It did not go out. It is kept, to be sent again or discarded.
    NotSent,
    /// Nothing was recorded, and why.
    Failed(MessageId),
}

/// The recording in hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRecording {
    /// The composer it is for: a room's, or a thread's.
    pub draft: DraftId,
    pub state: RecordingState,
    pub length: Duration,
    /// How loud the microphone is now, from 0 to 100.
    pub level: u8,
}

/// Records voice messages.
pub trait VoiceRecordingApi: Sized {
    /// Whether voice messages can be recorded here. Where they cannot, a GUI offers nothing.
    fn records_voice(&self) -> bool;

    /// The recording in hand, if any.
    fn voice_recording(&self) -> Arc<Observable<Option<VoiceRecording>>>;

    /// Record a voice message for the composer `draft`, with the microphone chosen for calls.
    /// Any other recording is discarded. The future ends once the microphone is open or
    /// refused.
    fn record_voice(&self, draft: &DraftId) -> BoxFuture<()>;

    /// Let go of the microphone, and keep what was recorded.
    fn stop_recording(&self);

    /// Let go of the microphone, and of what was recorded.
    fn discard_recording(&self);

    /// Send the recording to its composer's room or thread, as the answer that composer
    /// makes, if any. It stops first. How it goes shows in [`Self::voice_recording`], which
    /// is `None` once it is on its way.
    fn send_recording(&self, session: &Session<SignedIn>) -> BoxFuture<()>;
}
