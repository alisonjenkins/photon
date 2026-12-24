//! Creating a space: a room that groups other rooms.

use matrix_sdk::ruma::api::client::room::create_room::RoomPowerLevelsContentOverride;
use matrix_sdk::ruma::api::client::room::create_room::v3::{CreationContent, Request};
use matrix_sdk::ruma::int;
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;

use crate::SignedIn;
use crate::create_room::{CreateRoomError, NewRoom, request};

/// The `createRoom` request for the space `space`.
///
/// # Errors
/// [`CreateRoomError::InvalidUserId`] for an invitee that is not a user id.
fn space_request(space: &NewRoom) -> Result<Request, CreateRoomError> {
    let mut request = request(space)?;
    // There is nothing to encrypt: a space is not written in.
    request.initial_state.clear();
    let mut creation = CreationContent::new();
    creation.room_type = Some(RoomType::Space);
    request.creation_content = Raw::new(&creation).ok();
    // Clients without spaces show it as a room; nobody but its admins should write there.
    let mut levels = RoomPowerLevelsContentOverride::new();
    levels.events_default = Some(int!(100));
    levels.invite = Some(int!(50));
    request.power_level_content_override = Raw::new(&levels).ok();
    Ok(request)
}

/// Create `space` on the signed-in account's homeserver and return its id. The creator is in it;
/// it reaches the room list with the next sync.
///
/// # Errors
/// [`CreateRoomError::InvalidUserId`] for a bad invitee, before anything is sent;
/// [`CreateRoomError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(
    name = "space.create",
    skip_all,
    fields(session_id = %signed_in.session_id, privacy = ?space.privacy)
)]
pub async fn create_space(
    signed_in: &SignedIn,
    space: &NewRoom,
) -> Result<String, CreateRoomError> {
    let request = space_request(space)?;
    let created = signed_in
        .client
        .create_room(request)
        .await
        .map_err(|source| CreateRoomError::Request { source })?;
    let room_id = created.room_id().to_string();
    tracing::info!(%room_id, "space created");
    Ok(room_id)
}
