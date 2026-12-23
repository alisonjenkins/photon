//! Choosing the speaker everything the process plays comes out of.

use photon_types::MediaDevice;

/// Told the speakers a listing found, once.
pub type SpeakersFound = Box<dyn FnOnce(Vec<MediaDevice>) + Send>;

/// The process's one audio output, as far as choosing its speaker goes.
pub trait SpeakerOutput: Send + Sync {
    /// Look up the speakers and hand them to `found`. Returns at once: a stuck audio server
    /// may keep `found` waiting, never the caller.
    fn list(&self, found: SpeakersFound);

    /// Play through the speaker with this id from now on, or the system default for `None`.
    /// Returns at once; what is playing moves to it, and while it cannot be opened the
    /// system default plays instead.
    fn choose(&self, speaker: Option<&str>);

    /// Ring for incoming calls through the speaker with this id from now on, or through the
    /// one everything else plays through for `None`. While it cannot be opened that one rings.
    fn choose_ringing(&self, speaker: Option<&str>);
}
