//! [`EditRoomApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::photo_details::Unreadable;
use crate::photo_details::without_details;
use photon_api::edit_room::EditRoomApi;
use photon_api::edit_room::RoomEdit;
use photon_api::edit_room::RoomEditFailure;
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
        let strip = self.strips_photo_details();
        Some(Box::pin(
            async move {
                // All of them first, so a picture held back leaves the room as it was.
                let edits: Result<Vec<_>, _> =
                    edits.into_iter().map(|edit| port_edit(edit, strip)).collect();
                let edits = match edits {
                    Ok(edits) => edits,
                    Err(error) => {
                        tracing::warn!(%error, "room not changed");
                        shared.save_ended(generation, Some(RoomEditFailure::DetailsNotRemoved));
                        return false;
                    }
                };
                for edit in edits {
                    if let Err(error) = port.edit_room(room.to_string(), edit).await {
                        tracing::warn!(%error, "room not changed");
                        shared.save_ended(generation, Some(RoomEditFailure::Failed));
                        return false;
                    }
                }
                shared.save_ended(generation, None);
                true
            }
            .instrument(span),
        ))
    }
}

/// `edit` for the client, its picture without the place it was taken when `strip`.
fn port_edit(edit: RoomEdit, strip: bool) -> Result<photon_client::RoomEdit, Unreadable> {
    Ok(match edit {
        RoomEdit::Name(name) => photon_client::RoomEdit::Name(name),
        RoomEdit::Topic(topic) => photon_client::RoomEdit::Topic(topic),
        RoomEdit::Picture(bytes) if strip => {
            photon_client::RoomEdit::Picture(without_details(bytes)?)
        }
        RoomEdit::Picture(bytes) => photon_client::RoomEdit::Picture(bytes),
        RoomEdit::NoPicture => photon_client::RoomEdit::NoPicture,
        RoomEdit::Joins(choice) => photon_client::RoomEdit::Joins(choice),
        RoomEdit::Reads(who) => photon_client::RoomEdit::Reads(who),
    })
}
