//! Answering an invite: joining the room, or turning the invite down.
//!
//! Both act on a room the client already knows from sync. The room list reports the new
//! membership with the next sync; a declined room drops out of it, since left rooms are not
//! listed.

use std::time::Duration;

use matrix_sdk::room::Invite;
use matrix_sdk::{Room, RoomState};
use matrix_sdk::ruma::{IdParseError, RoomId};

use crate::SignedIn;
use crate::profile::mutual_rooms;
use crate::removed::one_line;
use crate::slow_join::wait_for_join;

/// Why an invite was not answered.
#[derive(Debug, thiserror::Error)]
pub enum InviteError {
    #[error("{room_id} is not a Matrix room id")]
    InvalidRoomId {
        room_id: String,
        #[source]
        source: IdParseError,
    },
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not take the answer to the invite to {room_id}")]
    Request {
        room_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
}

fn room(signed_in: &SignedIn, room_id: &str) -> Result<Room, InviteError> {
    let id = RoomId::parse(room_id).map_err(|source| InviteError::InvalidRoomId {
        room_id: room_id.to_owned(),
        source,
    })?;
    signed_in
        .client
        .get_room(&id)
        .ok_or_else(|| InviteError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// Who sent an invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inviter {
    pub user_id: String,
    /// The name they gave themselves in the invite, unchecked.
    pub name: Option<String>,
    /// What they wrote with the invite, on one line.
    pub message: Option<String>,
    /// The ids of the rooms they and the account have both joined, as far as this device knows.
    pub shared: Vec<String>,
}

/// How long to wait each time for an invite that is being stored, in milliseconds.
const STORING_MS: [u64; 4] = [50, 150, 400, 1_000];

/// What `room`'s invite says; `None` when it was answered or does not say who sent it.
///
/// Sync tells of a room before it has stored the invite, so one that was opened at once is
/// looked at again a few times.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn details(room: &Room) -> Option<Invite> {
    let mut waits = STORING_MS.into_iter();
    loop {
        let error = match room.invite_details().await {
            Ok(invite) => return Some(invite),
            Err(error) => error,
        };
        let wait = waits.next().filter(|_| room.state() == RoomState::Invited);
        let Some(wait) = wait else {
            tracing::debug!(%error, "the invite does not say who sent it");
            return None;
        };
        matrix_sdk::sleep::sleep(Duration::from_millis(wait)).await;
    }
}

/// Who invited the account to `room_id`, read from this device's store. `None` when the invite
/// was answered, or came without saying.
///
/// # Errors
/// [`InviteError::InvalidRoomId`] or [`InviteError::UnknownRoom`]. Rooms in common that can't be
/// read are left out, with a warning in the log.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.inviter", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn inviter(signed_in: &SignedIn, room_id: &str) -> Result<Option<Inviter>, InviteError> {
    let room = room(signed_in, room_id)?;
    let Some(invite) = details(&room).await else {
        return Ok(None);
    };
    let user_id = invite.inviter_id.to_string();
    let shared = mutual_rooms(signed_in, &user_id)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "rooms in common with who sent the invite were not read");
            Vec::new()
        });
    let message = invite.invitee.event().reason().and_then(one_line);
    Ok(Some(Inviter {
        user_id,
        message,
        name: invite
            .inviter
            .and_then(|member| member.display_name().map(str::to_owned)),
        shared,
    }))
}

/// The ids of the rooms `user_id` invited the account to and that wait for an answer, read from
/// this device's store. An invite that does not say who sent it is left out.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.invites_from", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn invites_from(signed_in: &SignedIn, user_id: &str) -> Vec<String> {
    let mut from = Vec::new();
    for room in signed_in.client.invited_rooms() {
        match room.invite_details().await {
            Ok(invite) if invite.inviter_id == user_id => from.push(room.room_id().to_string()),
            Ok(_) => {}
            Err(error) => tracing::debug!(%error, "an invite does not say who sent it"),
        }
    }
    tracing::debug!(count = from.len(), "invites from one person read");
    from
}

/// Accept the invite to `room_id`: join it.
///
/// # Errors
/// [`InviteError::InvalidRoomId`] or [`InviteError::UnknownRoom`] before anything is sent;
/// [`InviteError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.accept_invite", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn accept_invite(signed_in: &SignedIn, room_id: &str) -> Result<(), InviteError> {
    let room = &room(signed_in, room_id)?;
    let was_joined = room.state() == RoomState::Joined;
    wait_for_join(|| async move {
        // Sync may bring the room before the homeserver answers.
        if !was_joined && room.state() == RoomState::Joined {
            return Ok(());
        }
        room.join().await
    })
    .await
    .map_err(|source| InviteError::Request {
        room_id: room_id.to_owned(),
        source,
    })?;
    tracing::info!("invite accepted");
    Ok(())
}

/// Decline the invite to `room_id`: leave the room without joining it.
///
/// # Errors
/// [`InviteError::InvalidRoomId`] or [`InviteError::UnknownRoom`] before anything is sent;
/// [`InviteError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.decline_invite", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn decline_invite(signed_in: &SignedIn, room_id: &str) -> Result<(), InviteError> {
    room(signed_in, room_id)?
        .leave()
        .await
        .map_err(|source| InviteError::Request {
            room_id: room_id.to_owned(),
            source,
        })?;
    tracing::info!("invite declined");
    Ok(())
}
