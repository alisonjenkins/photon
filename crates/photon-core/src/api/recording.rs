//! [`RecordingApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use crate::recording::file_name;
use photon_api::Observable;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::recording::RecordingApi;
use photon_api::recording::RecordingVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

/// What the room is told, from the one who records.
const STARTED: &str = "I am recording the sound of this call on my computer.";
const STOPPED: &str = "I stopped recording this call.";

impl<P: CallsPort> RecordingApi for Core<P> {
    fn recording(&self) -> &Observable<RecordingVm> {
        self.calls.recording().vm()
    }

    fn start_recording(&self, _: &Session<SignedIn>, call: &Call<Joined>) -> BoxFuture<()> {
        let shared = Arc::clone(self.calls.recording());
        if !shared.prepare() {
            tracing::debug!("a recording runs already, or none can");
            return Box::pin(std::future::ready(()));
        }
        let room = call.room().clone();
        let told = self.port.tell_call(room.to_string(), STARTED.to_owned());
        let span = tracing::info_span!("call.record", %room);
        Box::pin(
            async move {
                if let Err(error) = told.await {
                    tracing::warn!(%error, "the room was not told of the recording");
                    shared.not_told();
                    return;
                }
                shared.begin(&room, &file_name(&jiff::ZonedDateTime::now()));
            }
            .instrument(span),
        )
    }

    fn stop_recording(&self, _: &Session<SignedIn>, call: &Call<Joined>) -> BoxFuture<()> {
        if !self.calls.recording().stop() {
            return Box::pin(std::future::ready(()));
        }
        let told = self
            .port
            .tell_call(call.room().to_string(), STOPPED.to_owned());
        Box::pin(async move {
            if let Err(error) = told.await {
                tracing::warn!(%error, "the room was not told that recording stopped");
            }
        })
    }

    fn forget_recording(&self) {
        self.calls.recording().forget();
    }
}
