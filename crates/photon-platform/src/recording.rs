//! Recording a call's sound to a file on this computer.

use std::sync::Arc;

/// The samples a second a recording has, in two interleaved channels.
pub const RECORDING_RATE: u32 = 48_000;

/// What a recording is made of.
pub trait RecordingSource: Send + Sync {
    /// Fill `stereo` with the next samples of the call. Where nothing was heard it is silent.
    fn next(&self, stereo: &mut [f32]);
}

/// Told, once and from any thread, that a recording ended by itself, with the reason.
pub type RecordingEnded = Box<dyn FnOnce(String) + Send>;

/// Writes recordings.
pub trait CallRecorder: Send + Sync {
    /// Start a new file called something like `name`, and write `source` to it as time passes.
    ///
    /// # Errors
    /// The reason, in words for the user, when no file could be made.
    fn start(
        &self,
        name: &str,
        source: Arc<dyn RecordingSource>,
        ended: RecordingEnded,
    ) -> Result<(), String>;

    /// Finish the file and say what it is called. It is whole on disk when this returns.
    ///
    /// # Errors
    /// The reason, in words for the user, when the end of it could not be written.
    fn stop(&self) -> Result<String, String>;
}
