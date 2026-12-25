//! [`VoiceMessagesApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::session::BoxFuture;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineRow;
use photon_api::voice_messages::VoiceMessagesApi;
use photon_api::voice_messages::VoicePlaying;
use photon_api::voice_messages::VoiceSpeed;
use photon_client::Media;
use photon_client::MediaSize;
use photon_platform::voice_player::VoicePlayer;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::clip_in_hand::After;
use crate::clip_in_hand::Asked;
use crate::clip_in_hand::ClipInHand;
use crate::media::off_thread;
use crate::ogg_opus;
use crate::spoken::Voices;

impl<P> Core<P> {
    /// Play voice messages with `player`. Without one each is a file to save.
    pub fn use_voice_player(&self, player: Arc<dyn VoicePlayer>) {
        self.media.voice.hand.use_player(player);
        self.media.voice.keep_speed(Arc::clone(&self.settings));
    }
}

impl<P: MessagesPort + Clone + Send + Sync + 'static> Core<P> {
    /// Plays the voice message that comes right after the one that ended.
    fn play_next(&self) -> After {
        let port = self.port.clone();
        // Weak, as this is held by the voices themselves.
        let voices = Arc::downgrade(&self.media.voice);
        let calls = Arc::downgrade(&self.calls);
        let timeline = Arc::downgrade(&self.timeline);
        Box::new(move |ended| {
            let (Some(voices), Some(calls)) = (voices.upgrade(), calls.upgrade()) else {
                return;
            };
            let Some(timeline) = timeline.upgrade() else {
                return;
            };
            let Some(next) = voice_after(&timeline.vm().snapshot().rows, ended) else {
                return;
            };
            let Some(media) = timeline.media_for(next.as_str()) else {
                return;
            };
            let port = port.clone();
            calls.spawn(Box::pin(async move {
                if let Asked::Fetch(turn) = ClipInHand::ask(&voices.hand, &next, None) {
                    play(&port, voices, turn, media).await;
                }
            }));
        })
    }
}

/// The voice message in the row right after that of `ended`.
fn voice_after(rows: &[TimelineRow], ended: &MediaKey) -> Option<MediaKey> {
    let voice = |row: &TimelineRow| match &row.attachment {
        Some(Attachment::Voice { key, .. }) => Some(MediaKey::new(Arc::clone(key))),
        _ => None,
    };
    let mut rows = rows.iter().skip_while(|row| voice(row).as_ref() != Some(ended));
    rows.nth(1).and_then(voice)
}

/// Fetches `media`, which is asked for as `turn`, and plays it.
fn play<P: MessagesPort>(
    port: &P,
    voice: Arc<Voices>,
    turn: u64,
    media: Media,
) -> impl Future<Output = ()> + use<P> {
    let fetch = port.fetch_media(media, MediaSize::Full);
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
        let clip = clip.map(|clip| voice.spoken(clip));
        ClipInHand::fetched(&voice.hand, turn, clip);
    }
    .instrument(tracing::info_span!("voice_messages.play"))
}

impl<P: MessagesPort + Clone + Send + Sync + 'static> VoiceMessagesApi for Core<P> {
    fn plays_voice_messages(&self) -> bool {
        self.media.voice.hand.can_play()
    }

    fn voice_playing(&self) -> Arc<Observable<Option<VoicePlaying>>> {
        self.media.voice.hand.seen()
    }

    fn play_voice(&self, key: &MediaKey, from: Option<Duration>) -> BoxFuture<()> {
        self.media.videos.hand.pause();
        let voice = Arc::clone(&self.media.voice);
        let Asked::Fetch(turn) = ClipInHand::ask(&voice.hand, key, from) else {
            return Box::pin(std::future::ready(()));
        };
        voice.hand.tell_after(|| self.play_next());
        Box::pin(play(&self.port, voice, turn, self.media_of(key)))
    }

    fn pause_voice(&self) {
        self.media.voice.hand.pause();
    }

    fn voice_speed(&self) -> &Observable<VoiceSpeed> {
        self.media.voice.speed()
    }

    fn set_voice_speed(&self, speed: VoiceSpeed) {
        self.media.voice.set_speed(speed);
    }
}
