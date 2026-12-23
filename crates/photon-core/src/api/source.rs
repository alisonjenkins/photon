//! [`SourceApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::source::SourceApi;
use photon_api::source::SourceState;
use photon_api::source::SourceVm;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;

impl<P: MessagesPort> SourceApi for Core<P> {
    fn source(&self) -> &Observable<Option<SourceVm>> {
        self.source.vm()
    }

    fn open_source(&self, _: &Session<SignedIn>, event: &EventId) -> Option<BoxFuture<()>> {
        let room = self.timeline.vm().snapshot().room.clone()?;
        self.source.show(event.clone(), SourceState::Loading);
        let reading = self.port.message_source(room.to_string(), event.to_string());
        let shared = Arc::clone(&self.source);
        let event = event.clone();
        Some(Box::pin(
            async move {
                let state = match reading.await {
                    Ok(source) => SourceState::Ready {
                        original: source.original.into(),
                        edit: source.edit.map(Arc::from),
                    },
                    Err(error) => {
                        tracing::warn!(%room, %event, %error, "message source not read");
                        SourceState::Failed
                    }
                };
                shared.read(event, state);
            }
            .instrument(tracing::info_span!("source.read")),
        ))
    }

    fn close_source(&self) {
        self.source.close();
    }
}
