//! [`MarkAllReadApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use super::room_menu::read_all;
use crate::room_label::can_be_marked;
use crate::rooms::failure_of;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::mark_all_read::MarkAllReadApi;
use photon_api::mark_all_read::MarkAllReadVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> MarkAllReadApi for Core<P> {
    fn mark_all_read(&self) -> &Observable<MarkAllReadVm> {
        self.mark_all_read.vm()
    }

    fn mark_listed_read(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let nav = self.rooms.nav().snapshot();
        let unread: Vec<RoomId> = rows
            .iter()
            .filter(|row| can_be_marked(row) && nav.visible.contains(&row.id))
            .map(|row| row.id.clone())
            .collect();
        if unread.is_empty() {
            return None;
        }
        let generation = self.mark_all_read.begin()?;
        let private = !self.read_receipts_shown();
        let span = tracing::info_span!("rooms.mark_all_read", rooms = unread.len());
        // Each request is only sent once it is awaited, so the homeserver gets one at a time.
        let asked: Vec<_> = unread
            .into_iter()
            .map(|room| (read_all(&self.port, room.to_string(), private), room))
            .collect();
        let shared = Arc::clone(&self.mark_all_read);
        let rooms = Arc::clone(&self.rooms);
        let timeline = Arc::clone(&self.timeline);
        Some(Box::pin(
            async move {
                let mut failure = None;
                for (asked, room) in asked {
                    if !shared.goes_on(generation) {
                        return;
                    }
                    match asked.await {
                        Ok(()) => {
                            rooms.mark(&room, |marks| marks.unread = false);
                            timeline.let_read(&room);
                        }
                        Err(error) => {
                            failure = Some(failure_of(&error, "Marking a room read"));
                        }
                    }
                }
                shared.ended(generation, failure);
            }
            .instrument(span),
        ))
    }
}
