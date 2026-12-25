//! [`VoiceMessagesApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::session::BoxFuture;
use photon_api::voice_messages::VoiceMessagesApi;
use photon_api::voice_messages::VoicePlaying;
use photon_client::MediaSize;
use photon_platform::voice_player::VoicePlayer;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::clip_in_hand::Asked;
use crate::clip_in_hand::ClipInHand;
use crate::media::off_thread;
use crate::ogg_opus;

impl<P> Core<P> {
    /// Play voice messages with `player`. Without one each is a file to save.
    pub fn use_voice_player(&self, player: Arc<dyn VoicePlayer>) {
        self.media.voice.use_player(player);
    }
}

impl<P: MessagesPort> VoiceMessagesApi for Core<P> {
    fn plays_voice_messages(&self) -> bool {
        self.media.voice.can_play()
    }

    fn voice_playing(&self) -> Arc<Observable<Option<VoicePlaying>>> {
        self.media.voice.seen()
    }

    fn play_voice(&self, key: &MediaKey, from: Option<Duration>) -> BoxFuture<()> {
        self.media.videos.hand.pause();
        let voice = Arc::clone(&self.media.voice);
        let Asked::Fetch(turn) = ClipInHand::ask(&voice, key, from) else {
            return Box::pin(std::future::ready(()));
        };
        let fetch = self.port.fetch_media(self.media_of(key), MediaSize::Full);
        Box::pin(
            async move {
                let clip = match fetch.await {
                    Ok(bytes) => match off_thread(move || ogg_opus::read(&bytes)).await {
                        Some(Ok(clip)) => Some(clip),
                        Some(Err(error)) => {
                            tracing::warn!(%error, "voice message not readable");
                            None
                        }
                        None => None,
                    },
                    Err(error) => {
                        tracing::warn!(%error, "voice message not fetched");
                        None
                    }
                };
                ClipInHand::fetched(&voice, turn, clip);
            }
            .instrument(tracing::info_span!("voice_messages.play")),
        )
    }

    fn pause_voice(&self) {
        self.media.voice.pause();
    }
}
