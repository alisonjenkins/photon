//! [`TextFileApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::media::MediaKey;
use photon_api::session::BoxFuture;
use photon_api::text_file::TextFileApi;
use photon_api::text_file::TextFileState;
use photon_api::text_file::TextFileVm;
use photon_client::MediaSize;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::media::off_thread;
use crate::text_file::read;

impl<P: MessagesPort> TextFileApi for Core<P> {
    fn text_file(&self) -> &Observable<Option<TextFileVm>> {
        self.text_file.vm()
    }

    fn open_text_file(&self, key: &MediaKey, name: &str) -> BoxFuture<()> {
        self.text_file.open(key.clone(), name);
        let fetch = self.port.fetch_media(self.media_of(key), MediaSize::Full);
        let shared = Arc::clone(&self.text_file);
        let key = key.clone();
        Box::pin(
            async move {
                let state = match fetch.await {
                    // Closed since: skip the work.
                    Ok(_) if !shared.waits(&key) => return,
                    Ok(bytes) => off_thread(move || read(&bytes))
                        .await
                        .unwrap_or(TextFileState::Failed),
                    Err(error) => {
                        tracing::warn!(%error, "text file not fetched");
                        TextFileState::Failed
                    }
                };
                shared.read(&key, state);
            }
            .instrument(tracing::info_span!("text_file.read")),
        )
    }

    fn close_text_file(&self) {
        self.text_file.close();
    }
}
