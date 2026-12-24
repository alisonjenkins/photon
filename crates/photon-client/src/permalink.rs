//! Permalinks to a message or a room: a `matrix.to` link anyone on any Matrix client can open.

use matrix_sdk::Room;
use matrix_sdk::ruma::{EventId, IdParseError, RoomId};

use crate::SignedIn;

/// Why a permalink was not made.
#[derive(Debug, thiserror::Error)]
pub enum PermalinkError {
    #[error("{id} is not a Matrix room or event id")]
    InvalidId {
        id: String,
        #[source]
        source: IdParseError,
    },
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the room's members could not be read to route the link")]
    Routing(#[source] matrix_sdk::Error),
}

fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, PermalinkError> {
    let room = RoomId::parse(room_id).map_err(|source| PermalinkError::InvalidId {
        id: room_id.to_owned(),
        source,
    })?;
    signed_in
        .client
        .get_room(&room)
        .ok_or_else(|| PermalinkError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// A `matrix.to` link to `event_id` in `room_id`.
///
/// Its `via` servers follow the spec's routing rules (the server of the room's most powerful
/// member, then the most common servers), so people on other servers can reach the room.
///
/// # Errors
/// [`PermalinkError::InvalidId`] or [`PermalinkError::UnknownRoom`] before anything is read;
/// [`PermalinkError::Routing`] when the room's members cannot be loaded.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.permalink", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn event_permalink(
    signed_in: &SignedIn,
    room_id: &str,
    event_id: &str,
) -> Result<String, PermalinkError> {
    let room = room_of(signed_in, room_id)?;
    let event = EventId::parse(event_id).map_err(|source| PermalinkError::InvalidId {
        id: event_id.to_owned(),
        source,
    })?;
    let link = room
        .matrix_to_event_permalink(event)
        .await
        .map_err(PermalinkError::Routing)?;
    Ok(link.to_string())
}

/// A `matrix.to` link to `room_id`: by its main address when it has one, and otherwise by its id
/// with the servers [`event_permalink`] names.
///
/// # Errors
/// As [`event_permalink`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.link", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn room_permalink(signed_in: &SignedIn, room_id: &str) -> Result<String, PermalinkError> {
    let link = room_of(signed_in, room_id)?
        .matrix_to_permalink()
        .await
        .map_err(PermalinkError::Routing)?;
    Ok(link.to_string())
}
