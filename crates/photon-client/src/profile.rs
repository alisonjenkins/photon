//! People's profiles: every field their server returns for them (spec 018).
//!
//! Since Matrix 1.16 (MSC4133) a profile is an open set of JSON fields, so this returns them
//! all, unchecked. `photon-core` decides which it trusts.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::profile::{ProfileFieldName, ProfileFieldValue};
use matrix_sdk::ruma::{RoomId, UserId};
use serde_json::{Map, Value};

use crate::SignedIn;

/// Why a profile was not read.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the profile could not be fetched")]
    Fetch(#[source] matrix_sdk::Error),
}

/// Why a field of the signed-in user's own profile was not saved.
#[derive(Debug, thiserror::Error)]
pub enum SaveProfileError {
    #[error("{key} cannot hold that value")]
    InvalidValue {
        key: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("the profile field could not be saved")]
    Save(#[source] matrix_sdk::Error),
}

/// Why the signed-in user's own picture was not changed.
#[derive(Debug, thiserror::Error)]
pub enum OwnPictureError {
    #[error("the file is not a picture")]
    NotAPicture,
    #[error("the homeserver did not take the picture")]
    Request(#[source] matrix_sdk::Error),
}

/// Why the rooms shared with someone were not read.
#[derive(Debug, thiserror::Error)]
pub enum MutualRoomsError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the local store could not be read")]
    Store(#[source] matrix_sdk::Error),
}

/// Why someone's name in a room was not read.
#[derive(Debug, thiserror::Error)]
pub enum RoomNameError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the local store could not be read")]
    Store(#[source] matrix_sdk::Error),
}

/// Every field of `user_id`'s profile, as their homeserver returns it.
///
/// # Errors
/// [`ProfileError::InvalidUserId`] for text that is not a user id; [`ProfileError::Fetch`]
/// when the server cannot be asked, or will not say (an unknown user, or one the server
/// keeps private).
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.fetch", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn fetch_profile(
    signed_in: &SignedIn,
    user_id: &str,
) -> Result<Map<String, Value>, ProfileError> {
    let id = UserId::parse(user_id).map_err(|_| ProfileError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let response = signed_in
        .client
        .account()
        .fetch_user_profile_of(&id)
        .await
        .map_err(ProfileError::Fetch)?;
    let fields: Map<String, Value> = response
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    tracing::debug!(fields = fields.len(), "profile read");
    Ok(fields)
}

/// The ids of the joined rooms `user_id` has also joined, as this device's store knows them.
///
/// Read locally, never from the server: MSC2666's endpoint is unstable and off on most
/// servers (spec 018 FR-006). Rooms whose members this device has not loaded yet may be
/// missed; the person's direct message never is, as its members are always loaded.
///
/// # Errors
/// [`MutualRoomsError::InvalidUserId`] for text that is not a user id;
/// [`MutualRoomsError::Store`] when the store cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.mutual_rooms", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn mutual_rooms(
    signed_in: &SignedIn,
    user_id: &str,
) -> Result<Vec<String>, MutualRoomsError> {
    let id = UserId::parse(user_id).map_err(|_| MutualRoomsError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let mut shared = Vec::new();
    for room in signed_in.client.joined_rooms() {
        let member = room
            .get_member_no_sync(&id)
            .await
            .map_err(MutualRoomsError::Store)?;
        if member.is_some_and(|member| *member.membership() == MembershipState::Join) {
            shared.push(room.room_id().to_string());
        }
    }
    tracing::debug!(count = shared.len(), "mutual rooms read");
    Ok(shared)
}

/// Set the signed-in user's own profile field `key` to `value`, or remove it for `None`.
///
/// Any key is sent as given: the core checks values before they get here (spec 018).
///
/// # Errors
/// [`SaveProfileError::InvalidValue`] when a stable field gets a value of the wrong type;
/// [`SaveProfileError::Save`] when the server refuses or cannot be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.save", skip_all, fields(session_id = %signed_in.session_id, key))]
pub async fn save_own_profile_field(
    signed_in: &SignedIn,
    key: &str,
    value: Option<Value>,
) -> Result<(), SaveProfileError> {
    let account = signed_in.client.account();
    match value {
        Some(value) => {
            let value = ProfileFieldValue::new(key, value).map_err(|source| {
                SaveProfileError::InvalidValue {
                    key: key.to_owned(),
                    source,
                }
            })?;
            account.set_profile_field(value).await
        }
        None => {
            account
                .delete_profile_field(ProfileFieldName::from(key))
                .await
        }
    }
    .map_err(SaveProfileError::Save)?;
    tracing::debug!("profile field saved");
    Ok(())
}

/// Upload `picture`, the bytes of a file in a format [`crate::picture_type`] knows, and make it
/// the signed-in user's own picture; `None` takes their picture away.
///
/// # Errors
/// [`OwnPictureError::NotAPicture`] before anything is sent; [`OwnPictureError::Request`] when
/// the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.set_picture", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn set_own_picture(
    signed_in: &SignedIn,
    picture: Option<Vec<u8>>,
) -> Result<(), OwnPictureError> {
    let account = signed_in.client.account();
    match picture {
        Some(bytes) => {
            let kind = crate::picture_type(&bytes)
                .and_then(|kind| kind.parse().ok())
                .ok_or(OwnPictureError::NotAPicture)?;
            account.upload_avatar(&kind, bytes).await.map(|_| ())
        }
        None => account.set_avatar_url(None).await,
    }
    .map_err(OwnPictureError::Request)?;
    tracing::info!("own picture changed");
    Ok(())
}

/// The name `user_id` goes by in `room_id`, as this device's store knows it.
///
/// That is the name on their membership there, which a person may set apart from their
/// global name (a "room nickname"). `None` when they set none, are not a member, or the room
/// is not known here.
///
/// # Errors
/// [`RoomNameError::InvalidUserId`] for text that is not a user id; [`RoomNameError::Store`]
/// when the store cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.room_name", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn room_name_of(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
) -> Result<Option<String>, RoomNameError> {
    let id = UserId::parse(user_id).map_err(|_| RoomNameError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let Some(room) = RoomId::parse(room_id)
        .ok()
        .and_then(|room_id| signed_in.client.get_room(&room_id))
    else {
        return Ok(None);
    };
    let member = room
        .get_member_no_sync(&id)
        .await
        .map_err(RoomNameError::Store)?;
    Ok(member.and_then(|member| member.display_name().map(ToOwned::to_owned)))
}
