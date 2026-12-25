//! [`ReadAloudApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::read_aloud::ReadAloudApi;
use photon_api::read_aloud::ReadAloudVm;
use photon_platform::speech::Speech;

use crate::Core;

impl<P> Core<P> {
    /// Offer to read messages aloud with `speech`.
    pub fn use_speech(&self, speech: Arc<dyn Speech>) {
        self.read_aloud.use_speech(speech);
    }
}

impl<P> ReadAloudApi for Core<P> {
    fn read_aloud(&self) -> &Observable<ReadAloudVm> {
        self.read_aloud.vm()
    }

    fn read_message(&self, event: &EventId) {
        let timeline = self.timeline.vm().snapshot();
        let thread = self.thread.vm().snapshot();
        let row = timeline
            .rows
            .iter()
            .chain(thread.rows.iter())
            .find(|row| row.event_id.as_ref() == Some(event));
        let Some(row) = row else {
            tracing::debug!(%event, "nothing read aloud: the message is not on show");
            return;
        };
        tracing::info!(%event, "reading a message aloud");
        self.read_aloud.read(event.clone(), row);
    }

    fn stop_reading(&self) {
        self.read_aloud.stop();
    }
}
