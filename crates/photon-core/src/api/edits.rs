//! [`EditsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::edits::EditsApi;
use photon_api::edits::EditsState;
use photon_api::edits::EditsVm;
use photon_api::edits::MessageVersion;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::local_time::Clock;
use crate::settings::sections::time::TimePrefs;

impl<P: MessagesPort> EditsApi for Core<P> {
    fn edits(&self) -> &Observable<Option<EditsVm>> {
        self.edits.vm()
    }

    fn open_edits(&self, _: &Session<SignedIn>, event: &EventId) -> Option<BoxFuture<()>> {
        let room = self.timeline.vm().snapshot().room.clone()?;
        self.edits.show(event.clone(), EditsState::Loading);
        let reading = self.port.message_edits(room.to_string(), event.to_string());
        let shared = Arc::clone(&self.edits);
        let clock = self
            .settings
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock();
        let event = event.clone();
        Some(Box::pin(
            async move {
                let state = match reading.await {
                    Ok(versions) => EditsState::Ready(
                        versions
                            .into_iter()
                            .map(|version| shown(version, &clock))
                            .collect(),
                    ),
                    Err(error) => {
                        tracing::warn!(%room, %event, %error, "a message's edits not read");
                        EditsState::Failed
                    }
                };
                shared.read(event, state);
            }
            .instrument(tracing::info_span!("edits.read")),
        ))
    }

    fn close_edits(&self) {
        self.edits.close();
    }
}

/// `version` with its time as `clock` writes it.
fn shown(version: photon_client::MessageVersion, clock: &Clock) -> MessageVersion {
    let at = version.timestamp_ms;
    MessageVersion {
        when: format!("{}, {}", clock.day(at), clock.time(at)).into(),
        text: version.body.map(Arc::from),
    }
}
