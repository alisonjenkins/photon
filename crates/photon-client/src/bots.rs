//! The bots that keep a room going (MSC4171's functional members), such as a bridge to another
//! network's own bot. They are not people: a bridged chat with one person stays a chat with one.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{OwnedUserId, RoomId};

use crate::SignedIn;

/// The joined and invited bots of `room`. The account itself is never one.
pub async fn bots_in(room: &Room) -> Vec<(OwnedUserId, MembershipState)> {
    let mut bots = Vec::new();
    for user_id in room.service_members().unwrap_or_default() {
        if user_id == room.own_user_id() {
            continue;
        }
        match room.get_member_no_sync(&user_id).await {
            Ok(Some(member)) => {
                let membership = member.membership().clone();
                if matches!(membership, MembershipState::Join | MembershipState::Invite) {
                    bots.push((user_id, membership));
                }
            }
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "cannot read a room's bot"),
        }
    }
    bots
}

/// How many of `room`'s joined members are people, and how many are bots.
pub async fn people_and_bots(room: &Room) -> (u64, u64) {
    let joined = bots_in(room)
        .await
        .into_iter()
        .filter(|(_, membership)| *membership == MembershipState::Join)
        .count();
    let bots = u64::try_from(joined).unwrap_or(u64::MAX);
    (room.joined_members_count().saturating_sub(bots), bots)
}

/// The user ids of `room_id`'s bots, as the room names them; none for a room this account does not
/// know.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.bots", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn room_bots(signed_in: &SignedIn, room_id: &str) -> Vec<String> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id));
    let Some(room) = room else {
        return Vec::new();
    };
    bots_in(&room)
        .await
        .iter()
        .map(|(user_id, _)| user_id.to_string())
        .collect()
}
