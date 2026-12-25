//! [`VideosApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use photon_api::Observable;
use photon_api::frames::FrameSink;
use photon_api::media::MediaKey;
use photon_api::session::BoxFuture;
use photon_api::videos::VideoPlaying;
use photon_api::videos::VideosApi;
use photon_client::MediaSize;
use photon_platform::video_player::VideoPlayer;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::clip_in_hand::Asked;
use crate::clip_in_hand::ClipInHand;
use crate::videos::read_video;

impl<P> Core<P> {
    /// Play videos with `player`. Without one each is a file to save.
    pub fn use_video_player(&self, player: Arc<dyn VideoPlayer>) {
        self.media.videos.hand.use_player(player);
    }
}

impl<P: MessagesPort> VideosApi for Core<P> {
    fn plays_videos(&self) -> bool {
        self.media.videos.hand.can_play()
    }

    fn video_playing(&self) -> Arc<Observable<Option<VideoPlaying>>> {
        self.media.videos.hand.seen()
    }

    fn play_video(&self, key: &MediaKey, from: Option<Duration>) -> BoxFuture<()> {
        self.media.voice.hand.pause();
        let hand = Arc::clone(&self.media.videos.hand);
        self.play_for_all(key, from);
        let Asked::Fetch(turn) = ClipInHand::ask(&hand, key, from) else {
            return Box::pin(std::future::ready(()));
        };
        let fetch = self.port.fetch_media(self.media_of(key), MediaSize::Full);
        Box::pin(
            async move {
                let clip = read_video(fetch).await;
                ClipInHand::fetched(&hand, turn, clip);
            }
            .instrument(tracing::info_span!("videos.play")),
        )
    }

    fn pause_video(&self) {
        self.media.videos.hand.pause();
        self.pause_for_all();
    }

    fn show_video(&self, sink: &mut impl FrameSink) {
        self.media.videos.show(sink);
    }
}
