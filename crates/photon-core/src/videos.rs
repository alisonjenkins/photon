//! The video in hand: its clip, and the slot its pictures come through.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::frames::FrameSink;
use photon_api::media::MediaKey;
use photon_api::videos::target;
use photon_platform::FrameSlot;
use photon_platform::video_player::VideoClip;
use photon_platform::video_player::VideoPlayer;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceRun;

use crate::call::frames::show_frame;
use crate::client_port::ClientPortError;
use crate::clip_file;
use crate::clip_in_hand::Clip;
use crate::clip_in_hand::ClipInHand;
use crate::media::off_thread;

/// A video, and where its pictures are put. Each has a slot of its own, so that nothing of the
/// one before is shown as it.
#[derive(Clone)]
pub struct SlottedVideo {
    pub clip: VideoClip,
    slot: FrameSlot,
}

impl SlottedVideo {
    pub fn new(clip: VideoClip) -> Self {
        Self {
            clip,
            slot: FrameSlot::default(),
        }
    }
}

impl Clip for SlottedVideo {
    type Player = dyn VideoPlayer;

    const NAME: &'static str = "video";

    fn lasts(&self) -> Duration {
        self.clip.length
    }

    fn play(self, player: &Self::Player, from: Duration, tell: TellVoice) -> VoiceRun {
        player.play(self.clip, from, self.slot, tell)
    }
}

/// The video in the file that `fetch` brings, if it can be played.
pub async fn read_video(
    fetch: impl Future<Output = Result<Vec<u8>, ClientPortError>>,
) -> Option<SlottedVideo> {
    match fetch.await {
        Ok(bytes) => match off_thread(move || clip_file::read(bytes)).await? {
            Ok(clip) => Some(SlottedVideo::new(clip)),
            Err(error) => {
                tracing::warn!(%error, "video not readable");
                None
            }
        },
        Err(error) => {
            tracing::warn!(%error, "video not fetched");
            None
        }
    }
}

#[derive(Default)]
pub struct Videos {
    pub hand: Arc<ClipInHand<SlottedVideo>>,
    /// The video whose picture the GUI holds.
    drawn: Mutex<Option<MediaKey>>,
}

impl Videos {
    /// See [`VideosApi::show_video`](photon_api::videos::VideosApi::show_video).
    pub fn show(&self, sink: &mut impl FrameSink) {
        let (key, clip) = self.hand.now().unzip();
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if drawn.is_some() && *drawn != key {
            sink.clear(&target());
            *drawn = None;
        }
        if let Some(video) = clip.flatten()
            && let Some(frame) = video.slot.take()
        {
            match show_frame(sink, &target(), &video.slot, frame) {
                Ok(()) => *drawn = key,
                Err(reason) => tracing::warn!(%reason, "dropped a picture of a video"),
            }
        }
        drop(drawn);
    }
}
