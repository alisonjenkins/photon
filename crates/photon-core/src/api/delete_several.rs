//! [`DeleteSeveralApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::delete_several::DeleteSeveralApi;
use photon_api::delete_several::SomeNotDeleted;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::MessagesPort;

impl<P: MessagesPort> DeleteSeveralApi for Core<P> {
    fn deletable(&self, picked: &[EventId]) -> Vec<EventId> {
        let shown = self.timeline.vm().snapshot();
        let may = shown.rows.iter().filter(|row| row.redact.is_some());
        may.filter_map(|row| row.event_id.as_ref())
            .filter(|event| picked.contains(event))
            .cloned()
            .collect()
    }

    fn delete_several(
        &self,
        _: &Session<SignedIn>,
        picked: &[EventId],
        reason: &str,
    ) -> BoxFuture<Result<(), SomeNotDeleted>> {
        let Some(showing) = self.timeline.open() else {
            return Box::pin(std::future::ready(Ok(())));
        };
        let reason = reason.trim();
        let reason = (!reason.is_empty()).then(|| reason.to_owned());
        // Each request goes out only when it is awaited, so the homeserver gets one at a time.
        let asked: Vec<_> = self
            .deletable(picked)
            .into_iter()
            .map(|event| {
                let room = showing.room.clone();
                self.port
                    .delete_message(room, event.to_string(), reason.clone())
            })
            .collect();
        Box::pin(
            async move {
                let mut result = Ok(());
                for asked in asked {
                    if let Err(error) = asked.await {
                        tracing::warn!(%error, cause = ?std::error::Error::source(&error), "message not deleted");
                        let edits = matches!(error, ClientPortError::EditsLeft);
                        // A message that is still there matters more than an edit that is.
                        if !edits {
                            result = Err(SomeNotDeleted::Messages);
                        } else if result.is_ok() {
                            result = Err(SomeNotDeleted::Edits);
                        }
                    }
                }
                result
            }
            .instrument(tracing::info_span!("timeline.delete_several")),
        )
    }
}
