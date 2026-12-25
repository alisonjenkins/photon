//! [`UnreadFromApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::unread_from::UnreadFromApi;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;

impl<P: RoomsPort> UnreadFromApi for Core<P> {
    fn mark_unread_from(
        &self,
        _: &Session<SignedIn>,
        event: &EventId,
    ) -> Option<BoxFuture<bool>> {
        let Some(marking) = self.timeline.begin_unread_from(event) else {
            tracing::warn!(%event, "mark ignored: the message is not on screen");
            return None;
        };
        let room = marking.showing.room.clone();
        let span = tracing::info_span!("timeline.mark_unread_from", %room, %event);
        let asked = self
            .port
            .mark_unread_from(room.clone(), event.to_string());
        let timeline = Arc::clone(&self.timeline);
        let rooms = Arc::clone(&self.rooms);
        let event = event.clone();
        Some(Box::pin(
            async move {
                let result = asked.await;
                if let Err(error) = &result {
                    tracing::warn!(%error, "room not marked unread");
                }
                let taken = result.is_ok();
                timeline.end_unread_from(&marking, taken.then_some(&event));
                if taken {
                    // The homeserver tells of it only with a later sync.
                    rooms.mark(&RoomId::new(room), |marks| marks.unread = true);
                }
                taken
            }
            .instrument(span),
        ))
    }
}
