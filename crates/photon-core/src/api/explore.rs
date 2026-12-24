//! [`ExploreApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::explore::Ask;
use crate::explore::Place;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::explore::ExploreApi;
use photon_api::explore::ExploreVm;
use photon_api::rooms::RoomKind;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> ExploreApi for Core<P> {
    fn exploring(&self) -> &Observable<Option<ExploreVm>> {
        self.explore.vm()
    }

    fn browse_rooms(&self, _: &Session<SignedIn>, query: &str) -> BoxFuture<()> {
        read(self, self.explore.list(Place::Public(query.to_owned()), None))
    }

    fn explore_space(&self, _: &Session<SignedIn>, space: RoomId) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows
            .iter()
            .find(|row| row.id == space && matches!(row.kind, RoomKind::Space { .. }))
        else {
            tracing::warn!(%space, "explore ignored: not a space in the list");
            return None;
        };
        let name = Some(Arc::clone(&row.name));
        Some(read(self, self.explore.list(Place::Space(space), name)))
    }

    fn more_rooms(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        self.explore.more().map(|ask| read(self, ask))
    }

    fn join_listed(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, rooms) = self.explore.begin_join()?;
        let span = tracing::info_span!("explore.join_listed", rooms = rooms.len());
        // Each request is only sent once it is awaited, so the homeserver gets one at a time.
        let asked: Vec<_> = rooms
            .into_iter()
            .map(|(room, address)| (room, self.port.join_room(address.room, address.via)))
            .collect();
        let shared = Arc::clone(&self.explore);
        Some(Box::pin(
            async move {
                for (room, asked) in asked {
                    let joined = asked.await;
                    if let Err(error) = &joined {
                        tracing::warn!(%error, %room, "a room of the space not joined");
                    }
                    if !shared.tried(generation, &room, joined.is_ok()) {
                        return;
                    }
                }
            }
            .instrument(span),
        ))
    }

    fn close_explore(&self) {
        self.explore.close();
    }
}

fn read<P: RoomsPort>(core: &Core<P>, ask: Ask) -> BoxFuture<()> {
    let answer = match ask.place {
        Place::Public(query) => core.port.public_rooms(query, ask.since),
        Place::Space(space) => core.port.space_rooms(space.to_string(), ask.since),
    };
    let shared = Arc::clone(&core.explore);
    let rooms = Arc::clone(&core.rooms);
    Box::pin(
        async move {
            let answer = answer.await;
            shared.arrived(ask.generation, answer, &rooms.list().snapshot());
        }
        .instrument(tracing::info_span!("explore.read")),
    )
}
