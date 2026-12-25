//! [`VoiceTextsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::session::BoxFuture;
use photon_api::voice_texts::{VoiceText, VoiceTextsApi, VoiceTextsVm};
use photon_client::MediaSize;
use photon_platform::captions::Captioner;
use photon_platform::voice_writer::VoiceWriter;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::{CallsPort, MessagesPort};
use crate::media::off_thread;
use crate::ogg_opus;
use crate::speech_model::SpeechModel;
use crate::voice_texts::Asked;

impl<P> Core<P> {
    /// Turn speech into words with the model `captioner` keeps: calls with itself, and voice
    /// messages with `writer`, where there is one. Offers both.
    pub fn use_speech_model(
        &self,
        captioner: Arc<dyn Captioner>,
        writer: Option<Arc<dyn VoiceWriter>>,
    ) {
        let settings = Arc::clone(&self.settings);
        self.fetched_models
            .use_speech(Arc::clone(&captioner), Arc::clone(&settings));
        let model = Arc::new(SpeechModel::new(Arc::clone(&captioner)));
        if let Some(writer) = writer {
            self.media.texts.use_writer(writer, Arc::clone(&model));
        }
        let captions = self.calls.captions();
        captions.use_captioner(captioner, model, settings);
    }
}

impl<P: CallsPort + MessagesPort> VoiceTextsApi for Core<P> {
    fn voice_texts(&self) -> &Observable<VoiceTextsVm> {
        self.media.texts.vm()
    }

    fn write_out_voice(&self, key: &MediaKey, fetch: bool) -> BoxFuture<()> {
        let texts = Arc::clone(&self.media.texts);
        let Asked::Write { turn, fetch } = texts.ask(key, fetch) else {
            return Box::pin(std::future::ready(()));
        };
        let fetcher = self.port.file_fetcher();
        let message = self.port.fetch_media(self.media_of(key), MediaSize::Full);
        let captions = Arc::clone(self.calls.captions());
        let key = key.clone();
        Box::pin(
            async move {
                if let Some(model) = fetch {
                    let (shown, of) = (Arc::clone(&texts), key.clone());
                    let progress = move |percent| {
                        shown.show(&of, turn, VoiceText::Fetching { percent })
                    };
                    let came = match fetcher {
                        Ok(fetcher) => model.fetch(&fetcher, Arc::new(progress)).await,
                        Err(error) => Err(error.to_string()),
                    };
                    captions.count_missing();
                    if let Err(reason) = came {
                        return texts.failed(&key, turn, reason);
                    }
                }
                let clip = match message.await {
                    Ok(bytes) => off_thread(move || ogg_opus::read(&bytes))
                        .await
                        .unwrap_or(Err(ogg_opus::Unreadable::Damaged))
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                texts.write(&key, turn, clip);
            }
            .instrument(tracing::info_span!("voice_messages.write_out")),
        )
    }

    fn hide_voice_text(&self, key: &MediaKey) {
        self.media.texts.hide(key);
    }
}
