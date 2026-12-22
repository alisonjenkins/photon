//! Leaving a joined room. The room drops out of the room list with the next sync, since left
//! rooms are not listed.

use matrix_sdk::ruma::RoomId;

use crate::SignedIn;

/// Why a room was not left.
#[derive(Debug, thiserror::Error)]
pub enum LeaveError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not let the account leave {room_id}")]
    Request {
        room_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
}

/// Leave the room `room_id`.
///
/// # Errors
/// [`LeaveError::UnknownRoom`] before anything is sent; [`LeaveError::Request`] when the
/// homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.leave", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn leave_room(signed_in: &SignedIn, room_id: &str) -> Result<(), LeaveError> {
    let unknown = || LeaveError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    room.leave().await.map_err(|source| LeaveError::Request {
        room_id: room_id.to_owned(),
        source,
    })?;
    tracing::info!("room left");
    Ok(())
}
