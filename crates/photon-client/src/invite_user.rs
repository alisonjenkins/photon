//! Inviting someone to a room.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{RoomId, UserId};

use crate::SignedIn;

/// What came of inviting someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invited {
    Sent,
    /// They have joined or were invited before; nothing was sent.
    AlreadyThere,
    /// They are banned from the room; nothing was sent.
    Banned,
}

/// Why nobody could be invited.
#[derive(Debug, thiserror::Error)]
pub enum InviteUserError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the homeserver did not take the invite")]
    Request(#[source] matrix_sdk::Error),
}

/// Invite `user_id` to the room `room_id`, unless they are in it, invited or banned.
///
/// # Errors
/// [`InviteUserError::UnknownRoom`] and [`InviteUserError::InvalidUserId`] before anything is
/// sent; [`InviteUserError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.invite", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn invite_user(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
) -> Result<Invited, InviteUserError> {
    let unknown = || InviteUserError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let user = UserId::parse(user_id).map_err(|_| InviteUserError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    // The homeserver answers all of these with the same refusal, so they are told apart here.
    // Someone who cannot be looked up is left to the homeserver.
    let membership = match room.get_member(&user).await {
        Ok(member) => member.map(|member| member.membership().clone()),
        Err(error) => {
            tracing::debug!(%error, "membership not read before inviting");
            None
        }
    };
    match membership {
        Some(MembershipState::Join | MembershipState::Invite) => return Ok(Invited::AlreadyThere),
        Some(MembershipState::Ban) => return Ok(Invited::Banned),
        _ => {}
    }
    room.invite_user_by_id(&user)
        .await
        .map_err(InviteUserError::Request)?;
    tracing::info!("invited");
    Ok(Invited::Sent)
}
