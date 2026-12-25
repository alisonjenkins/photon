//! Moderating a room: removing, banning and unbanning people, and changing their power level.

use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::power_levels::{RoomPowerLevels, UserPowerLevel};
use matrix_sdk::ruma::{Int, RoomId, UserId};
use matrix_sdk::{Room, RoomMemberships};

use crate::timeouts;
use crate::{RoomMember, SignedIn};

/// Where someone stands in a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Joined,
    Invited,
    Banned,
    /// Never there, left, or removed.
    Away,
}

/// Someone's place in a room, and what the account may do about them.
///
/// The powers follow the room's power levels alone: whether there is anyone to remove, or a ban
/// to lift, is for [`Self::standing`] to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each power is granted on its own"
)]
pub struct MemberPowers {
    pub standing: Standing,
    /// Their power level; [`i64::MAX`] for a room creator, who outranks every level.
    pub level: i64,
    /// The account's own, likewise.
    pub own_level: i64,
    /// The level of someone nobody gave one.
    pub default_level: i64,
    pub may_remove: bool,
    pub may_ban: bool,
    pub may_unban: bool,
    pub may_change_level: bool,
}

/// One thing to do about someone in a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moderation {
    /// Make them leave, or take their invite back. They can come back if the room lets them.
    Remove { reason: Option<String> },
    /// Make them leave and keep them out.
    Ban { reason: Option<String> },
    /// Let them join again.
    Unban,
    /// Give them this power level; the room's default level takes theirs away.
    SetLevel(i64),
    /// Let them only read until this time, in milliseconds since the Unix epoch.
    TimeOut { until: u64 },
    /// End that now.
    EndTimeout,
}

/// Why someone was not moderated, or their place in the room not read.
#[derive(Debug, thiserror::Error)]
pub enum ModerationError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("{level} is not a power level")]
    InvalidLevel { level: i64 },
    #[error("the homeserver did not take it")]
    Request(#[source] matrix_sdk::Error),
    #[error("what the homeserver keeps does not read")]
    Unreadable(#[source] serde_json::Error),
}

pub fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, ModerationError> {
    RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| ModerationError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

fn user_of(user_id: &str) -> Result<matrix_sdk::ruma::OwnedUserId, ModerationError> {
    UserId::parse(user_id).map_err(|_| ModerationError::InvalidUserId {
        user_id: user_id.to_owned(),
    })
}

/// `user_id`'s place in the room `room_id`, and what the account may do about them.
///
/// # Errors
/// [`ModerationError::UnknownRoom`] and [`ModerationError::InvalidUserId`] before anything is
/// read; [`ModerationError::Request`] when the room's members cannot be fetched.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.member_powers", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn member_powers(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
) -> Result<MemberPowers, ModerationError> {
    let room = room_of(signed_in, room_id)?;
    let user = user_of(user_id)?;
    let member = room
        .get_member(&user)
        .await
        .map_err(ModerationError::Request)?;
    let standing = member.map_or(Standing::Away, |member| match member.membership() {
        MembershipState::Join => Standing::Joined,
        MembershipState::Invite => Standing::Invited,
        MembershipState::Ban => Standing::Banned,
        _ => Standing::Away,
    });
    let levels = room.power_levels_or_default().await;
    Ok(powers_over(&levels, room.own_user_id(), &user, standing))
}

/// Whether `user_id` may remove the account from the room `room_id`.
///
/// # Errors
/// [`ModerationError::UnknownRoom`] and [`ModerationError::InvalidUserId`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.may_be_removed_by", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn may_be_removed_by(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
) -> Result<bool, ModerationError> {
    let room = room_of(signed_in, room_id)?;
    let user = user_of(user_id)?;
    let levels = room.power_levels_or_default().await;
    Ok(levels.user_can_kick_user(&user, room.own_user_id()))
}

fn powers_over(
    levels: &RoomPowerLevels,
    me: &UserId,
    user: &UserId,
    standing: Standing,
) -> MemberPowers {
    MemberPowers {
        standing,
        level: number(levels.for_user(user)),
        own_level: number(levels.for_user(me)),
        default_level: i64::from(levels.users_default),
        may_remove: levels.user_can_kick_user(me, user),
        may_ban: levels.user_can_ban_user(me, user),
        may_unban: levels.user_can_unban_user(me, user),
        may_change_level: levels.user_can_change_user_power_level(me, user),
    }
}

/// `level` as a number; a creator's, which has none, as [`i64::MAX`].
pub fn number(level: UserPowerLevel) -> i64 {
    match level {
        UserPowerLevel::Int(level) => i64::from(level),
        // Infinite: a room creator. The enum is non-exhaustive.
        _ => i64::MAX,
    }
}

/// The people banned from `room_id`.
///
/// # Errors
/// [`ModerationError::UnknownRoom`] for a room this account does not know;
/// [`ModerationError::Request`] when the members cannot be fetched.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.banned", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn banned_members(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<Vec<RoomMember>, ModerationError> {
    let banned = room_of(signed_in, room_id)?
        .members(RoomMemberships::BAN)
        .await
        .map_err(ModerationError::Request)?;
    tracing::debug!(count = banned.len(), "banned people read");
    Ok(banned.iter().map(RoomMember::from_sdk).collect())
}

/// The people invited to `room_id` who have not answered yet.
///
/// # Errors
/// [`ModerationError::UnknownRoom`] for a room this account does not know;
/// [`ModerationError::Request`] when the members cannot be fetched.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.invited", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn invited_members(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<Vec<RoomMember>, ModerationError> {
    let invited = room_of(signed_in, room_id)?
        .members(RoomMemberships::INVITE)
        .await
        .map_err(ModerationError::Request)?;
    tracing::debug!(count = invited.len(), "invited people read");
    Ok(invited.iter().map(RoomMember::from_sdk).collect())
}

/// Do `moderation` to `user_id` in the room `room_id`.
///
/// # Errors
/// [`ModerationError::UnknownRoom`], [`ModerationError::InvalidUserId`] and
/// [`ModerationError::InvalidLevel`] before anything is sent; [`ModerationError::Request`] when
/// the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.moderate", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn moderate(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
    moderation: Moderation,
) -> Result<(), ModerationError> {
    let room = room_of(signed_in, room_id)?;
    let user = user_of(user_id)?;
    match moderation {
        Moderation::Remove { reason } => room.kick_user(&user, reason.as_deref()).await,
        Moderation::Ban { reason } => room.ban_user(&user, reason.as_deref()).await,
        Moderation::Unban => room.unban_user(&user, None).await,
        Moderation::SetLevel(level) => {
            let level =
                Int::try_from(level).map_err(|_| ModerationError::InvalidLevel { level })?;
            room.update_power_levels(vec![(&user, level)])
                .await
                .map(|_| ())
        }
        Moderation::TimeOut { until } => {
            return timeouts::time_out(signed_in, &room, &user, until).await;
        }
        Moderation::EndTimeout => return timeouts::end_timeout(signed_in, &room, &user).await,
    }
    .map_err(ModerationError::Request)?;
    tracing::info!("moderated");
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::TimelineEventType;
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::{room_version_rules::AuthorizationRules, user_id};

    use super::*;

    fn levels() -> RoomPowerLevels {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users = [
            (user_id!("@admin:example.org").to_owned(), 100.into()),
            (user_id!("@admin2:example.org").to_owned(), 100.into()),
            (user_id!("@mod:example.org").to_owned(), 50.into()),
        ]
        .into();
        // As a homeserver makes a room: a moderator may not touch the power levels.
        content.events = [(TimelineEventType::RoomPowerLevels, 100.into())].into();
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            [],
        )
    }

    fn may(me: &UserId, user: &UserId) -> [bool; 4] {
        let powers = powers_over(&levels(), me, user, Standing::Joined);
        [
            powers.may_remove,
            powers.may_ban,
            powers.may_unban,
            powers.may_change_level,
        ]
    }

    #[test]
    fn power_reaches_only_those_below_and_oneself_for_the_level_alone() {
        let admin = user_id!("@admin:example.org");
        let moderator = user_id!("@mod:example.org");
        let member = user_id!("@bob:example.org");
        assert_eq!(may(admin, moderator), [true; 4]);
        assert_eq!(may(admin, user_id!("@admin2:example.org")), [false; 4]);
        assert_eq!(may(admin, admin), [false, false, false, true]);
        assert_eq!(may(moderator, member), [true, true, true, false]);
        assert_eq!(may(moderator, admin), [false; 4]);
        assert_eq!(may(member, moderator), [false; 4]);
    }

    #[test]
    fn a_creator_outranks_every_level() {
        assert_eq!(number(UserPowerLevel::Infinite), i64::MAX);
        assert_eq!(number(UserPowerLevel::Int(50.into())), 50);
    }
}
