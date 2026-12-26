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
        let row = self.row_of(event);
        let Some((_, row)) = row else {
            tracing::debug!(%event, "nothing read aloud: the message is not on show");
            return;
        };
        tracing::info!(%event, "reading a message aloud");
        self.read_aloud.read(event.clone(), &row);
    }

    fn newly_said(&self) -> Vec<String> {
        let session = self.session.vm().snapshot();
        let me = session.user.as_ref().map(|user| &user.user_id);
        self.newly_said.take(&self.timeline.vm().snapshot(), me)
    }

    fn stop_reading(&self) {
        self.read_aloud.stop();
    }
}
