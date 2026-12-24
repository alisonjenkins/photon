//! Looking a room up by its address and joining it.

use matrix_sdk::RoomState;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::room::{JoinRuleSummary, RoomType};
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName, RoomId, RoomOrAliasId};

use crate::SignedIn;
use crate::slow_join::wait_for_join;

/// Who may join a room, as its server says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomEntry {
    Open,
    /// Members of another room or space.
    Members,
    /// Only with an invite, which this account does not have.
    InviteOnly,
    Unknown,
}

/// Whether this account can ask to be let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRequests {
    /// The room takes none, or this account has no need to ask.
    Closed,
    Open,
    /// This account asked, and nobody has answered.
    Sent,
}

/// A room as its server shows it from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRoom {
    pub room_id: String,
    pub name: Option<String>,
    pub topic: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
    pub people: u64,
    pub space: bool,
    pub entry: RoomEntry,
    pub requests: JoinRequests,
    pub joined: bool,
}

/// Why a room was not looked up or joined.
#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    #[error("no room was found at the address")]
    NotFound,
    #[error("the room needs an invite")]
    NotInvited,
    #[error("the homeserver could not be asked about the room")]
    Request(#[source] matrix_sdk::Error),
}

impl From<matrix_sdk::Error> for JoinError {
    fn from(source: matrix_sdk::Error) -> Self {
        match source.client_api_error_kind() {
            Some(ErrorKind::NotFound) => Self::NotFound,
            Some(ErrorKind::Forbidden) => Self::NotInvited,
            _ => Self::Request(source),
        }
    }
}

fn parse(
    address: &str,
    via: &[String],
) -> Result<(OwnedRoomOrAliasId, Vec<OwnedServerName>), JoinError> {
    let address = RoomOrAliasId::parse(address).map_err(|_| JoinError::NotFound)?;
    // A link's broken server is no reason to refuse the ones that work.
    let via = via
        .iter()
        .filter_map(|server| OwnedServerName::try_from(server.as_str()).ok())
        .collect();
    Ok((address, via))
}

/// Look up the room at `address`, an alias or an id, asking `via`'s servers too.
///
/// # Errors
/// [`JoinError::NotFound`] when no server shows a room there; [`JoinError::NotInvited`] when
/// one refuses to; [`JoinError::Request`] when the homeserver cannot be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.look_up", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn look_up_room(
    signed_in: &SignedIn,
    address: &str,
    via: &[String],
) -> Result<FoundRoom, JoinError> {
    let (address, via) = parse(address, via)?;
    let found = signed_in.client.get_room_preview(&address, via).await?;
    let invited = found.state == Some(RoomState::Invited);
    Ok(FoundRoom {
        room_id: found.room_id.to_string(),
        name: found
            .name
            .or_else(|| found.canonical_alias.map(|alias| alias.to_string())),
        topic: found.topic.filter(|topic| !topic.trim().is_empty()),
        avatar: found.avatar_url.map(|url| url.to_string()),
        people: found.num_joined_members,
        space: found.room_type == Some(RoomType::Space),
        entry: if invited {
            RoomEntry::Open
        } else {
            entry(found.join_rule.as_ref())
        },
        requests: requests(found.state, found.join_rule.as_ref()),
        joined: found.state == Some(RoomState::Joined),
    })
}

const fn entry(rule: Option<&JoinRuleSummary>) -> RoomEntry {
    match rule {
        Some(JoinRuleSummary::Public) => RoomEntry::Open,
        Some(JoinRuleSummary::Restricted(_) | JoinRuleSummary::KnockRestricted(_)) => {
            RoomEntry::Members
        }
        // Asking is not joining: it only leads to an invite.
        Some(JoinRuleSummary::Invite | JoinRuleSummary::Knock | JoinRuleSummary::Private) => {
            RoomEntry::InviteOnly
        }
        _ => RoomEntry::Unknown,
    }
}

const fn requests(state: Option<RoomState>, rule: Option<&JoinRuleSummary>) -> JoinRequests {
    match (state, rule) {
        (Some(RoomState::Knocked), _) => JoinRequests::Sent,
        (
            None | Some(RoomState::Left),
            Some(JoinRuleSummary::Knock | JoinRuleSummary::KnockRestricted(_)),
        ) => JoinRequests::Open,
        _ => JoinRequests::Closed,
    }
}

/// Ask to be let in to the room at `address`, an alias or an id, through `via`'s servers. The
/// people who can answer see `reason`.
///
/// # Errors
/// As [`look_up_room`]; [`JoinError::NotInvited`] when the room does not take requests.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.ask_to_join", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn ask_to_join(
    signed_in: &SignedIn,
    address: &str,
    via: &[String],
    reason: Option<String>,
) -> Result<(), JoinError> {
    let (address, via) = parse(address, via)?;
    signed_in.client.knock(address, reason, via).await?;
    tracing::info!("asked to join a room");
    Ok(())
}

/// Take back the request to join the room `room_id`.
///
/// # Errors
/// [`JoinError::NotFound`] for a room this account does not know; [`JoinError::Request`] when
/// the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.take_back_request", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn take_back_request(signed_in: &SignedIn, room_id: &str) -> Result<(), JoinError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or(JoinError::NotFound)?;
    // An answer may have come meanwhile; leaving would then undo it.
    if room.state() == RoomState::Knocked {
        room.leave().await?;
        tracing::info!("request to join taken back");
    }
    Ok(())
}

/// Join the room at `address`, an alias or an id, through `via`'s servers, and return its id.
///
/// # Errors
/// As [`look_up_room`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.join", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn join_room(
    signed_in: &SignedIn,
    address: &str,
    via: &[String],
) -> Result<String, JoinError> {
    let (address, via) = parse(address, via)?;
    let client = &signed_in.client;
    let room = wait_for_join(|| client.join_room_by_id_or_alias(&address, &via)).await?;
    tracing::info!("room joined");
    Ok(room.room_id().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_that_takes_knocks_needs_an_invite_until_knocking_is_built() {
        assert_eq!(entry(Some(&JoinRuleSummary::Public)), RoomEntry::Open);
        assert_eq!(entry(Some(&JoinRuleSummary::Knock)), RoomEntry::InviteOnly);
        assert_eq!(entry(Some(&JoinRuleSummary::Invite)), RoomEntry::InviteOnly);
        assert_eq!(entry(None), RoomEntry::Unknown);
    }

    #[test]
    fn a_broken_via_server_is_left_out_and_the_rest_are_kept() {
        let via = ["b.org".to_owned(), "not a server".to_owned()];
        let parsed = parse("#room:a.org", &via).map(|(_, via)| via);
        assert!(parsed.is_ok_and(|via| via.iter().map(|server| server.as_str()).eq(["b.org"])));
        assert!(matches!(parse("room", &[]), Err(JoinError::NotFound)));
    }

    #[test]
    fn a_request_is_offered_only_where_the_room_takes_one() {
        use RoomState::{Invited, Joined, Knocked, Left};
        let knock = JoinRuleSummary::Knock;
        for (state, rule, expected) in [
            (None, Some(&knock), JoinRequests::Open),
            (Some(Left), Some(&knock), JoinRequests::Open),
            (Some(Knocked), None, JoinRequests::Sent),
            (Some(Invited), Some(&knock), JoinRequests::Closed),
            (Some(Joined), Some(&knock), JoinRequests::Closed),
            (Some(RoomState::Banned), Some(&knock), JoinRequests::Closed),
            (None, Some(&JoinRuleSummary::Invite), JoinRequests::Closed),
            (None, None, JoinRequests::Closed),
        ] {
            assert_eq!(requests(state, rule), expected, "{state:?} {rule:?}");
        }
    }
}
