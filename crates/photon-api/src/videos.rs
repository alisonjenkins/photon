//! Playing the videos and the sound files of the open room (spec 021 M7). A song is played as a
//! video without pictures, and is called a video here too.
//!
//! One plays at a time, and no voice message with it. It stops when another starts, when
//! another room opens, and on sign-out.

use std::sync::Arc;
use std::time::Duration;

use crate::frames::FrameSink;
use crate::frames::FrameTarget;
use crate::frames::VideoTrack;
use crate::ids::stand_ins;
use crate::media::MediaKey;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::voice_messages::VoicePlaying;

/// The video in hand. It goes through the same states as a voice message.
pub type VideoPlaying = VoicePlaying;

/// Stands for the video among the tiles pictures are shown on. No user has this name.
const VIDEO: &str = "chat-video";

/// Where the pictures of the video in hand are shown.
#[must_use]
pub fn target() -> FrameTarget {
    let (user, device) = stand_ins(VIDEO);
    FrameTarget {
        user,
        device,
        track: VideoTrack::Screen,
    }
}

/// Plays videos.
pub trait VideosApi: Sized {
    /// Whether videos can play here. Where they cannot, a GUI shows each as a file.
    fn plays_videos(&self) -> bool;

    /// The video in hand: loading, playing, paused or failed. `None` again once it was seen to
    /// its end.
    fn video_playing(&self) -> Arc<Observable<Option<VideoPlaying>>>;

    /// Play the video `key`: from `from`, or else from where it was paused, or its start. Any
    /// other stops. The future ends once it plays or has failed, which
    /// [`Self::video_playing`] says.
    fn play_video(&self, key: &MediaKey, from: Option<Duration>) -> BoxFuture<()>;

    /// Pause the one that plays, or give up fetching it.
    fn pause_video(&self);

    /// Lend the newest picture of the video in hand to `sink`, on [`target`], and take the last
    /// one away once the video is over or another is in hand. The core asks for a frame when
    /// there is a new one.
    fn show_video(&self, sink: &mut impl FrameSink);
}
