//! Changing a room's name, topic and picture, and who gets in.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::power_levels::{RoomPowerLevels, RoomPowerLevelsEventContent};
use matrix_sdk::ruma::{Int, RoomId, UserId};
use photon_api::keeping::KeepFor;
use photon_api::room_access::{JoinChoice, WhoReads};
use photon_api::room_rules::RoomAction;

use crate::SignedIn;
use crate::room_access::{history_rule, join_rule, joins_from};
use crate::keeping::RuleError;
use crate::keeping::keep_for;
use crate::room_rules::set_needed;

/// Which of a room's details the account may change.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent power, not a state"
)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RoomEditPowers {
    pub name: bool,
    pub topic: bool,
    pub picture: bool,
    pub joins: bool,
    pub reads: bool,
    /// The power level an action needs.
    pub rules: bool,
    /// The addresses the room names.
    pub addresses: bool,
    /// How long messages last.
    pub keeps: bool,
}

/// One change to a room.
#[derive(Clone, PartialEq, Eq)]
pub enum RoomEdit {
    Name(String),
    Topic(String),
    /// A picture's file, in a format [`picture_type`] knows.
    Picture(Vec<u8>),
    NoPicture,
    Joins(JoinChoice),
    /// The members of these spaces, besides those who may join as it is.
    JoinsFrom(Vec<String>),
    Reads(WhoReads),
    /// The power level this action needs.
    Needs(RoomAction, i64),
    /// How long messages last.
    Keeps(KeepFor),
}

/// Why a room was not changed.
#[derive(Debug, thiserror::Error)]
pub enum EditRoomError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the file is not a picture")]
    NotAPicture,
    #[error("{level} is not a power level")]
    InvalidLevel { level: i64 },
    #[error("the homeserver did not take the change")]
    Request(#[source] matrix_sdk::Error),
    #[error("how long messages last was not changed")]
    Keeping(#[source] RuleError),
}

/// The type of the picture in `bytes`, from how it starts, of those every client shows.
#[must_use]
pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// Make `edit` to the room `room_id`.
///
/// # Errors
/// [`EditRoomError::UnknownRoom`], [`EditRoomError::NotAPicture`] and
/// [`EditRoomError::InvalidLevel`] before anything is sent;
/// [`EditRoomError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.edit", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn edit_room(
    signed_in: &SignedIn,
    room_id: &str,
    edit: RoomEdit,
) -> Result<(), EditRoomError> {
    let unknown = || EditRoomError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    match edit {
        RoomEdit::Name(name) => room.set_name(name).await.map(drop),
        RoomEdit::Topic(topic) => room.set_room_topic(&topic).await.map(drop),
        RoomEdit::Picture(bytes) => {
            let kind = picture_type(&bytes)
                .and_then(|kind| kind.parse().ok())
                .ok_or(EditRoomError::NotAPicture)?;
            room.upload_avatar(&kind, bytes, None).await.map(drop)
        }
        RoomEdit::NoPicture => room.remove_avatar().await.map(drop),
        RoomEdit::Joins(choice) => {
            let rule = join_rule(choice);
            room.privacy_settings().update_join_rule(rule).await
        }
        RoomEdit::JoinsFrom(spaces) => {
            // An id from the room's own rule or the room list; one that is neither is no space.
            let spaces = spaces
                .iter()
                .filter_map(|space| RoomId::parse(space).ok())
                .collect();
            let both = room
                .clone_info()
                .room_version_rules_or_default()
                .authorization
                .knock_restricted_join_rule;
            let rule = joins_from(room.join_rule().as_ref(), spaces, both);
            room.privacy_settings().update_join_rule(rule).await
        }
        RoomEdit::Reads(who) => {
            let rule = history_rule(who);
            room.privacy_settings()
                .update_room_history_visibility(rule)
                .await
        }
        RoomEdit::Needs(action, level) => {
            let level = Int::try_from(level).map_err(|_| EditRoomError::InvalidLevel { level })?;
            require(&room, action, level).await
        }
        RoomEdit::Keeps(keep) => {
            keep_for(&room, keep).await.map_err(EditRoomError::Keeping)?;
            Ok(())
        }
    }
    .map_err(EditRoomError::Request)?;
    tracing::info!("room changed");
    Ok(())
}

/// Make `action` need `level` in `room`, leaving its other power levels as they are.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn require(room: &Room, action: RoomAction, level: Int) -> matrix_sdk::Result<()> {
    let mut levels = room.power_levels().await?;
    set_needed(&mut levels, action, level);
    let content = RoomPowerLevelsEventContent::try_from(levels)?;
    room.send_state_event(content).await.map(drop)
}

/// What `me` may change in a room with these power levels.
pub fn edit_powers(levels: &RoomPowerLevels, me: &UserId) -> RoomEditPowers {
    let may = |kind| levels.user_can_send_state(me, kind);
    RoomEditPowers {
        name: may(StateEventType::RoomName),
        topic: may(StateEventType::RoomTopic),
        picture: may(StateEventType::RoomAvatar),
        joins: may(StateEventType::RoomJoinRules),
        reads: may(StateEventType::RoomHistoryVisibility),
        rules: may(StateEventType::RoomPowerLevels),
        addresses: may(StateEventType::RoomCanonicalAlias),
        keeps: may(StateEventType::RoomRetention),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_known_by_how_it_starts_not_by_its_name() {
        assert_eq!(picture_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(picture_type(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(picture_type(b"GIF89a"), Some("image/gif"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        for other in [&b"RIFF\0\0\0\0WAVEfmt "[..], b"RIFF", b"<svg/>", b""] {
            assert_eq!(picture_type(other), None);
        }
    }
}
