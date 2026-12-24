//! Finding the message nearest a time.

use matrix_sdk::HttpError;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::api::client::room::get_event_by_timestamp::v1::Request;

use crate::SignedIn;

/// Why no message was found.
#[derive(Debug, thiserror::Error)]
pub enum EventNearError {
    #[error("{room_id} is not the id of a room")]
    InvalidRoomId { room_id: String },
    #[error("the homeserver gave no event of {room_id} near that time")]
    Request {
        room_id: String,
        #[source]
        source: Box<HttpError>,
    },
}

/// The id of the first event of `room_id` at `unix_ms` or after it; when the homeserver has none,
/// the last before it.
///
/// # Errors
/// [`EventNearError::InvalidRoomId`] before anything is sent; [`EventNearError::Request`] when
/// the homeserver has neither, or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.event_near", skip(signed_in, unix_ms), fields(session_id = %signed_in.session_id))]
pub async fn event_near(
    signed_in: &SignedIn,
    room_id: &str,
    unix_ms: u64,
) -> Result<String, EventNearError> {
    let id = RoomId::parse(room_id).map_err(|_| EventNearError::InvalidRoomId {
        room_id: room_id.to_owned(),
    })?;
    let time = MilliSecondsSinceUnixEpoch(UInt::new_saturating(unix_ms));
    let after = signed_in.client.send(Request::since(id.clone(), time)).await;
    let found = match after {
        Ok(found) => Ok(found),
        Err(error) if error.as_client_api_error().is_some() => {
            signed_in.client.send(Request::until(id, time)).await
        }
        Err(error) => Err(error),
    };
    found
        .map(|found| found.event_id.to_string())
        .map_err(|source| EventNearError::Request {
            room_id: room_id.to_owned(),
            source: Box::new(source),
        })
}
