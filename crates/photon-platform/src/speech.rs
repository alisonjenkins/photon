//! The computer's own voice, which reads text aloud.

/// Why text was not read aloud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechError {
    /// The computer has no speech service, or it could not be started.
    NoService,
    /// The service stopped answering, or took nothing of what it was given.
    Failed,
}

/// Told once how the reading ended: to its end or stopped, or why it could not be done.
pub type SpeechEnded = Box<dyn FnOnce(Result<(), SpeechError>) + Send>;

/// The desktop's speech service. Neither call waits for it.
pub trait Speech: Send + Sync {
    /// Read `text` aloud in the user's own voice settings, in place of what is being read.
    fn say(&self, text: String, ended: SpeechEnded);

    /// Stop reading.
    fn stop(&self);
}
