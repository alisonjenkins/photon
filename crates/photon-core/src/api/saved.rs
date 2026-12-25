//! [`SavedApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::saved::SaveFailed;
use photon_api::saved::SavedApi;
use photon_api::saved::SavedVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::MOST_SAVED;
use photon_client::SavedRef;
use tracing::Instrument;

use crate::Core;
use crate::client_port::SavedPort;

impl<P: SavedPort + Clone + Send + 'static> SavedApi for Core<P> {
    fn saved(&self) -> &Observable<SavedVm> {
        self.saved.vm()
    }

    fn read_saved(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let generation = self.saved.generation();
        let read = self.port.saved_refs();
        let shared = Arc::clone(&self.saved);
        Box::pin(
            async move { shared.refs(generation, read.await) }
                .instrument(tracing::info_span!("saved.read")),
        )
    }

    fn open_saved_list(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let generation = self.saved.open();
        let read = self.port.saved_messages();
        let shared = Arc::clone(&self.saved);
        Box::pin(
            async move { shared.listed(generation, read.await) }
                .instrument(tracing::info_span!("saved.list")),
        )
    }

    fn close_saved_list(&self) {
        self.saved.close();
    }

    fn set_saved(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        event: &EventId,
        saved: bool,
    ) -> BoxFuture<Result<(), SaveFailed>> {
        let id = SavedRef {
            room_id: room.to_string(),
            event_id: event.to_string(),
        };
        let port = self.port.clone();
        let shared = Arc::clone(&self.saved);
        let reminders = Arc::clone(&self.reminders);
        let session = reminders.session();
        Box::pin(
            async move {
                let _turn = shared.turn.lock().await;
                let known = shared.vm().snapshot().events.len();
                if saved && known >= MOST_SAVED {
                    return Err(SaveFailed::Full { most: MOST_SAVED });
                }
                let generation = shared.generation();
                match port.set_saved(id, saved).await {
                    Ok(refs) => {
                        shared.changed(generation, &refs);
                        reminders.keep_saved(session, &refs);
                        Ok(())
                    }
                    Err(error) => {
                        tracing::warn!(%error, "saved messages not changed");
                        Err(SaveFailed::Refused)
                    }
                }
            }
            .instrument(tracing::info_span!("saved.set", saved)),
        )
    }
}
