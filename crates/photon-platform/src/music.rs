//! Hearing which music the person listens to.

use std::sync::Arc;

use crate::games::Watching;

/// A piece of music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
}

/// Called with the music that plays now, or `None` once none does. May run on any thread, so it
/// must only hand the news on.
pub type MusicSink = Arc<dyn Fn(Option<Track>) + Send + Sync>;

/// Tells which music plays on this computer.
pub trait MusicWatch: Send + Sync {
    /// Starts listening and calls `on_change` with each change, first for music that already
    /// plays. Listening stops when the returned guard is dropped.
    fn watch(&self, on_change: MusicSink) -> Watching;
}
