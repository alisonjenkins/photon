//! [`SmallerApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::smaller::SmallerApi;
use photon_platform::video_reader::VideoReader;
use tracing::Instrument as _;

use crate::Core;
use crate::media::off_thread;
use crate::smaller;

impl<P> Core<P> {
    /// Make videos smaller with what `reader` decodes. Without one they are sent as they are.
    pub fn use_video_reader(&self, reader: Arc<dyn VideoReader>) {
        self.media.shrinking.use_reader(reader);
    }
}

impl<P> SmallerApi for Core<P> {
    #[tracing::instrument(name = "smaller.picture", skip_all, fields(bytes = bytes.len()))]
    fn smaller_picture(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)> {
        Box::pin(async move {
            // The file is kept back, to send it as it is should the work fail.
            let file = Arc::new(bytes);
            let read = Arc::clone(&file);
            let made = off_thread(move || smaller::smaller(&read)).await.flatten();
            let Some(made) = made else {
                let bytes = Arc::try_unwrap(file).unwrap_or_else(|file| file.to_vec());
                return (filename, bytes);
            };
            tracing::info!(before = file.len(), after = made.bytes.len(), "made smaller");
            (made.name(&filename), made.bytes)
        })
    }

    fn shrinks_videos(&self) -> bool {
        self.media.shrinking.reads() && self.device_checks().devices().is_some()
    }

    fn smaller_video(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)> {
        let work = self.media.shrinking.video(self.device_checks().devices(), filename, bytes);
        Box::pin(work.instrument(tracing::info_span!("smaller.video")))
    }

    fn shrinking(&self) -> Arc<Observable<Option<u8>>> {
        self.media.shrinking.seen()
    }

    fn stop_shrinking(&self) {
        self.media.shrinking.stop();
    }
}
