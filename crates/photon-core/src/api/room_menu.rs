//! [`RoomMenuApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::RoomsPort;
use crate::room_label::is_unread;
use crate::rooms::failure_of;
use crate::rooms::port_tag;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::Membership;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::RoomMarks;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> RoomMenuApi for Core<P> {
    fn room_menu(&self) -> &Observable<Option<RoomMenuVm>> {
        self.room_menu.vm()
    }

    #[tracing::instrument(name = "room_menu.open", skip_all, fields(%room))]
    fn open_room_menu(&self, room: &RoomId) {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows
            .iter()
            .find(|row| row.id == *room && row.membership == Membership::Joined)
        else {
            tracing::debug!("menu ignored: the user is not in the room");
            return;
        };
        self.room_menu.open(RoomMenuVm {
            room: room.clone(),
            tag: row.tag,
            unread: is_unread(row),
            busy: false,
            failure: None,
        });
    }

    fn close_room_menu(&self) {
        self.room_menu.close();
    }

    fn tag_room(&self, _: &Session<SignedIn>, tag: RoomTag) -> Option<BoxFuture<()>> {
        let tag = port_tag(tag);
        self.mark_room(
            "Moving the room in the list",
            |port, room| port.set_room_tag(room, tag),
            move |marks| marks.tag = tag,
        )
    }

    fn mark_room_read(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let private = !self.read_receipts_shown();
        self.mark_room(
            "Marking the room read",
            |port, room| port.mark_room_read(room, private),
            |marks| marks.unread = false,
        )
    }

    fn mark_room_unread(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        self.mark_room(
            "Marking the room unread",
            RoomsPort::mark_room_unread,
            |marks| marks.unread = true,
        )
    }
}

impl<P: RoomsPort> Core<P> {
    /// Ask `request` of the port for the menu's room. Once it is done `mark` shows in the list,
    /// which the homeserver reports only with a later sync.
    fn mark_room(
        &self,
        operation: &'static str,
        request: impl FnOnce(&P, String) -> BoxFuture<Result<(), ClientPortError>>,
        mark: impl FnOnce(&mut RoomMarks) + Send + 'static,
    ) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_menu.begin()?;
        let span = tracing::info_span!("room_menu.mark", %room, operation);
        let asked = request(&self.port, room.to_string());
        let menu = Arc::clone(&self.room_menu);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                match asked.await {
                    Ok(()) => {
                        rooms.mark(&room, mark);
                        menu.ended(generation, None);
                    }
                    Err(error) => menu.ended(generation, Some(failure_of(&error, operation))),
                }
            }
            .instrument(span),
        ))
    }
}
