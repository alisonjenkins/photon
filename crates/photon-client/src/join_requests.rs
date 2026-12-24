//! The people who ask to join a room.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::room::JoinRule;
use matrix_sdk::{Room, RoomMemberships};

/// Someone who asked to join a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    pub user_id: String,
    pub display_name: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
    /// What they said about why.
    pub reason: Option<String>,
}

/// The people asking to join `room`, by user id; none for an account that `levels` give no power
/// to answer them.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn join_requests(room: &Room, levels: &RoomPowerLevels) -> Vec<JoinRequest> {
    let me = room.own_user_id();
    let may_answer = levels.user_can_invite(me) || levels.user_can_kick(me);
    // Elsewhere nobody can ask, so a big room's members are not fetched for nothing.
    let takes_requests = matches!(
        room.join_rule(),
        Some(JoinRule::Knock | JoinRule::KnockRestricted(_))
    );
    if !may_answer || !takes_requests {
        return Vec::new();
    }
    let asking = match room.members(RoomMemberships::KNOCK).await {
        Ok(asking) => asking,
        Err(error) => {
            tracing::warn!(%error, "requests to join not read; the panel shows none");
            return Vec::new();
        }
    };
    let mut asking: Vec<JoinRequest> = asking
        .iter()
        .map(|member| JoinRequest {
            user_id: member.user_id().to_string(),
            display_name: member.display_name().map(ToOwned::to_owned),
            avatar: member.avatar_url().map(ToString::to_string),
            reason: member.event().reason().map(ToOwned::to_owned),
        })
        .collect();
    asking.sort_by(|a, b| a.user_id.cmp(&b.user_id));
    asking
}
