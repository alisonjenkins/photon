//! Turning down what other apps play while people in a call speak.

/// How loud other apps play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OthersLevel {
    /// As they like, and Photon does not look at them.
    #[default]
    LeftAlone,
    /// As they like for now, though somebody may speak at any moment.
    Full,
    /// At this many percent of their own volume.
    Lowered(u8),
}

/// The other apps of the desktop that play sound.
///
/// Dropping it gives every app its own volume back, and waits until that is done.
pub trait OtherApps: Send + Sync {
    /// Play other apps at `level` from now on, apps that start later among them. Returns at
    /// once. The implementation fades, and waits a moment before it goes back to
    /// [`OthersLevel::Full`], so that a pause between two sentences does not pump the sound.
    /// An app's own volume setting never changes; a failure is logged.
    fn set(&self, level: OthersLevel);
}
