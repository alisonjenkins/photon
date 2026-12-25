//! [`SpaceRoomsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::space_rooms::SpaceChange;
use photon_api::space_rooms::SpaceRoom;
use photon_api::space_rooms::SpaceRoomsApi;
use photon_api::space_rooms::SpaceRoomsVm;
use std::collections::HashSet;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + 'static> SpaceRoomsApi for Core<P> {
    fn space_rooms(&self) -> &Observable<Option<SpaceRoomsVm>> {
        self.space_rooms.vm()
    }

    fn open_space_rooms(&self, _: &Session<SignedIn>, space: RoomId) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let known = |row: &RoomRow| row.id == space && matches!(row.kind, RoomKind::Space { .. });
        if !rows.iter().any(known) {
            tracing::warn!(%space, "rooms not listed: not a space in the list");
            return None;
        }
        let read = self.port.space_children(space.to_string());
        let generation = self.space_rooms.open(space);
        let shared = Arc::clone(&self.space_rooms);
        Some(Box::pin(
            async move { shared.arrived(generation, read.await) }
                .instrument(tracing::info_span!("space_rooms.read")),
        ))
    }

    fn rooms_to_add(&self, query: &str) -> Vec<SpaceRoom> {
        let open = self.space_rooms.vm().snapshot();
        let Some(open) = open.as_ref() else {
            return Vec::new();
        };
        let held: HashSet<&RoomId> = open.rooms.iter().map(|room| &room.room).collect();
        let query = query.to_lowercase();
        let rows = self.rooms.list().snapshot();
        rows.iter()
            .filter(|row| can_be_added(row) && row.id != open.space && !held.contains(&row.id))
            .filter(|row| {
                let name = row.name.to_lowercase();
                query.split_whitespace().all(|word| name.contains(word))
            })
            .map(space_room)
            .collect()
    }

    fn change_space(
        &self,
        _: &Session<SignedIn>,
        change: SpaceChange,
    ) -> Option<BoxFuture<()>> {
        let added = match &change {
            SpaceChange::Add(room) => {
                let rows = self.rooms.list().snapshot();
                let row = rows.iter().find(|row| row.id == *room);
                row.filter(|row| can_be_added(row)).map(space_room)
            }
            _ => None,
        };
        let change = self.space_rooms.start(&change, added)?;
        let span = tracing::info_span!(
            "space_rooms.change",
            space = %change.space,
            requests = change.edits.len()
        );
        let port = self.port.clone();
        let shared = Arc::clone(&self.space_rooms);
        Some(Box::pin(
            async move {
                let space = change.space.to_string();
                for edit in change.edits.clone() {
                    if let Err(error) = port.edit_space_child(space.clone(), edit).await {
                        tracing::warn!(%error, "the space was not changed, or only in part");
                        let read = port.space_children(space).await;
                        shared.not_saved(change.generation, read);
                        return;
                    }
                }
                shared.saved(change);
            }
            .instrument(span),
        ))
    }

    fn close_space_rooms(&self) {
        self.space_rooms.close();
    }
}

fn can_be_added(row: &RoomRow) -> bool {
    row.membership == Membership::Joined && !row.replaced && row.kind != RoomKind::Direct
}

fn space_room(row: &RoomRow) -> SpaceRoom {
    SpaceRoom {
        room: row.id.clone(),
        name: Arc::clone(&row.name),
        avatar: row.avatar.clone(),
    }
}
