//! [`ForwardApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::forward::ForwardApi;
use photon_api::forward::ForwardVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::forward::Rooms;
use crate::present::preview;

/// How much of the message the card shows, in characters.
const PREVIEW_CHARS: usize = 120;

impl<P: MessagesPort> ForwardApi for Core<P> {
    fn forwarding(&self) -> &Observable<Option<ForwardVm>> {
        self.forward.vm()
    }

    #[tracing::instrument(name = "forward.open", skip_all, fields(%event))]
    fn open_forward(&self, event: &EventId) -> bool {
        let timeline = self.timeline.vm().snapshot();
        let row = timeline
            .rows
            .iter()
            .find(|row| row.event_id.as_ref() == Some(event) && row.acts.forward);
        let (Some(from), Some(row)) = (timeline.room.clone(), row) else {
            tracing::warn!("not a message that can be forwarded");
            return false;
        };
        let says = preview(&row.body, PREVIEW_CHARS).into();
        self.rooms
            .with_encrypted(|rooms| self.forward.open(from, event.clone(), says, rooms));
        true
    }

    fn find_forward_rooms(&self, query: &str) {
        self.rooms
            .with_encrypted(|rooms| self.forward.find(query, rooms));
    }

    fn forward_to(&self, _: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<()>> {
        let asked = self
            .rooms
            .with_encrypted(|rooms: Rooms<'_>| self.forward.begin(room, rooms))?;
        let sending = self.port.forward_message(
            asked.from.to_string(),
            asked.event.to_string(),
            asked.to.to_string(),
        );
        let shared = Arc::clone(&self.forward);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                let answer = sending.await;
                if let Err(error) = &answer {
                    tracing::warn!(to = %asked.to, %error, "message not forwarded");
                }
                rooms.with_encrypted(|rooms| {
                    shared.ended(&asked, answer.is_ok(), rooms);
                });
            }
            .instrument(tracing::info_span!("forward.send")),
        ))
    }

    fn close_forward(&self) {
        self.forward.close();
    }
}
