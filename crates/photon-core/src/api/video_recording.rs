//! [`VideoRecordingApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::DraftId;
use photon_api::Observable;
use photon_api::drafts::DraftAttachment;
use photon_api::session::BoxFuture;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::VideoRecording;
use photon_api::video_recording::VideoRecordingApi;
use tracing::Instrument as _;

use crate::Core;
use crate::video_recording::films_screen;
use crate::video_recording::record;

impl<P> VideoRecordingApi for Core<P> {
    fn records_video(&self, source: FilmSource) -> bool {
        cfg!(not(target_arch = "wasm32"))
            && self.device_checks().devices().is_some()
            && (source == FilmSource::Camera || films_screen(&self.media.films))
    }

    fn video_recording(&self) -> Arc<Observable<Option<VideoRecording>>> {
        self.media.films.seen()
    }

    fn record_video(&self, draft: &DraftId, source: FilmSource) -> BoxFuture<()> {
        let checks = self.device_checks();
        let Some(devices) = checks.devices().cloned() else {
            tracing::warn!("no camera to record a video with");
            return Box::pin(std::future::ready(()));
        };
        Box::pin(
            record(
                Arc::clone(&self.media.films),
                devices,
                Arc::clone(self.calls.camera_effects()),
                checks.chosen(),
                draft.clone(),
                source,
            )
            .instrument(tracing::info_span!("video_recording.record")),
        )
    }

    fn stop_video(&self) {
        self.media.films.stop();
    }

    fn finish_video(&self) -> BoxFuture<Option<(DraftId, DraftAttachment)>> {
        let films = Arc::clone(&self.media.films);
        Box::pin(
            async move { films.finish().await }
                .instrument(tracing::info_span!("video_recording.finish")),
        )
    }

    fn discard_video(&self) {
        self.media.films.discard();
    }
}
