//! [`EditRoomApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::edit_room::EditRoomApi;
use photon_api::edit_room::RoomEdit;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + 'static> EditRoomApi for Core<P> {
    fn edit_room(&self, _: &Session<SignedIn>, edits: Vec<RoomEdit>) -> Option<BoxFuture<bool>> {
        let (generation, room, edits) = self.room_info.start_save(edits)?;
        let span = tracing::info_span!("room_info.save", %room, edits = edits.len());
        let port = self.port.clone();
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                for edit in edits {
                    if let Err(error) = port.edit_room(room.to_string(), port_edit(edit)).await {
                        tracing::warn!(%error, "room not changed");
                        shared.save_ended(generation, false);
                        return false;
                    }
                }
                shared.save_ended(generation, true);
                true
            }
            .instrument(span),
        ))
    }
}

fn port_edit(edit: RoomEdit) -> photon_client::RoomEdit {
    match edit {
        RoomEdit::Name(name) => photon_client::RoomEdit::Name(name),
        RoomEdit::Topic(topic) => photon_client::RoomEdit::Topic(topic),
        RoomEdit::Picture(bytes) => photon_client::RoomEdit::Picture(bytes),
        RoomEdit::NoPicture => photon_client::RoomEdit::NoPicture,
        RoomEdit::Joins(choice) => photon_client::RoomEdit::Joins(choice),
        RoomEdit::JoinsFrom(spaces) => photon_client::RoomEdit::JoinsFrom(
            spaces.iter().map(ToString::to_string).collect(),
        ),
        RoomEdit::Reads(who) => photon_client::RoomEdit::Reads(who),
    }
}
