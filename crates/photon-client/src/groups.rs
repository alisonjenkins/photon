//! Groups of people in a room that can be mentioned together (spec 021 B111).
//!
//! Matrix has none, so a room's groups are a state event of our own, under an empty state key,
//! that other clients ignore. The room's power levels say who may write it. Like all room
//! state it is not encrypted, so the homeserver can read the names and who is in them. A
//! mention of a group goes out as one of each person in it, so that every client notifies them.

use matrix_sdk::Room;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use photon_matrixrtc::namespace::extension_name;
use serde::Deserialize;
use serde::Serialize;

use crate::SignedIn;
use crate::moderation::ModerationError;
use crate::moderation::room_of;

/// The most people in a group, so that a message to one stays small.
pub const MOST_IN_GROUP: usize = 100;
/// The most groups in a room. A state event holds 64 KiB.
const MOST_GROUPS: usize = 50;

/// Some of a room's people, under a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Without the `@` that a mention puts before it.
    pub name: String,
    /// User ids, sorted.
    pub members: Vec<String>,
}

/// A room's groups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomGroups {
    /// By name.
    pub groups: Vec<Group>,
    /// The account may change them.
    pub may_change: bool,
}

/// Why a group was not changed.
#[derive(Debug, thiserror::Error)]
pub enum GroupsError {
    #[error(transparent)]
    Room(#[from] ModerationError),
    #[error("the group, or the room's list of them, is full")]
    Full,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Content {
    #[serde(default)]
    groups: Vec<Group>,
}

/// The type of the state event that holds a room's groups.
#[must_use]
pub fn groups_event_type() -> String {
    extension_name("groups")
}

/// The groups of the room `room_id`, asked of the homeserver.
///
/// # Errors
/// [`ModerationError::UnknownRoom`]; [`ModerationError::Request`] when the homeserver does not
/// answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.groups", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn room_groups(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<RoomGroups, ModerationError> {
    let room = room_of(signed_in, room_id)?;
    let groups = read(&room).await?;
    tracing::debug!(count = groups.len(), "groups read");
    Ok(RoomGroups {
        groups,
        may_change: may_change(&room).await,
    })
}

/// Puts `user_id` in the group `name` of the room `room_id`, or takes them out, and returns the
/// groups as they then are. A group starts with its first member and ends with its last.
///
/// # Errors
/// [`GroupsError::Room`] for a room or person this account does not know, and when the
/// homeserver refuses; [`GroupsError::Full`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.set_in_group", skip_all, fields(session_id = %signed_in.session_id, within))]
pub async fn set_in_group(
    signed_in: &SignedIn,
    room_id: &str,
    user_id: &str,
    name: &str,
    within: bool,
) -> Result<RoomGroups, GroupsError> {
    let room = room_of(signed_in, room_id)?;
    if UserId::parse(user_id).is_err() {
        return Err(GroupsError::Room(ModerationError::InvalidUserId {
            user_id: user_id.to_owned(),
        }));
    }
    // Read just before writing, so that what somebody else changed is kept.
    let mut groups = read(&room).await?;
    if change(&mut groups, user_id, name, within)? {
        let content = serde_json::to_value(Content {
            groups: groups.clone(),
        })
        .map_err(ModerationError::Unreadable)?;
        room.send_state_event_raw(&groups_event_type(), "", content)
            .await
            .map_err(ModerationError::Request)?;
    }
    Ok(RoomGroups {
        groups,
        may_change: may_change(&room).await,
    })
}

/// Puts `user_id` in the group `name` of `groups`, or takes them out. Whether that changed
/// anything.
///
/// # Errors
/// [`GroupsError::Full`].
pub fn change(
    groups: &mut Vec<Group>,
    user_id: &str,
    name: &str,
    within: bool,
) -> Result<bool, GroupsError> {
    let folded = name.to_lowercase();
    let count = groups.len();
    let known = groups
        .iter_mut()
        .find(|group| group.name.to_lowercase() == folded);
    let Some(group) = known else {
        if !within {
            return Ok(false);
        }
        if count >= MOST_GROUPS {
            return Err(GroupsError::Full);
        }
        groups.push(Group {
            name: name.to_owned(),
            members: vec![user_id.to_owned()],
        });
        sort(groups);
        return Ok(true);
    };
    let inside = group.members.iter().any(|member| member == user_id);
    if inside == within {
        return Ok(false);
    }
    if !within {
        group.members.retain(|member| member != user_id);
        groups.retain(|group| !group.members.is_empty());
        return Ok(true);
    }
    if group.members.len() >= MOST_IN_GROUP {
        return Err(GroupsError::Full);
    }
    group.members.push(user_id.to_owned());
    group.members.sort();
    Ok(true)
}

fn sort(groups: &mut [Group]) {
    groups.sort_by_cached_key(|group| group.name.to_lowercase());
}

/// `content`'s groups, whoever wrote them: sorted, none empty and none too large.
fn groups_in(content: Content) -> Vec<Group> {
    let mut groups = content.groups;
    for group in &mut groups {
        group.members.sort();
        group.members.dedup();
        group.members.truncate(MOST_IN_GROUP);
    }
    groups.retain(|group| !group.name.trim().is_empty() && !group.members.is_empty());
    groups.truncate(MOST_GROUPS);
    sort(&mut groups);
    groups
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn may_change(room: &Room) -> bool {
    let levels = room.power_levels_or_default().await;
    let event = StateEventType::from(groups_event_type());
    levels.user_can_send_state(room.own_user_id(), event)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn read(room: &Room) -> Result<Vec<Group>, ModerationError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(groups_event_type()),
        String::new(),
    );
    // The SDK would try a failing homeserver for ever.
    let once = RequestConfig::new().disable_retry();
    match room.client().send(request).with_request_config(once).await {
        // Content that does not read is nobody's group, and the next change replaces it.
        Ok(answer) => Ok(groups_in(
            serde_json::from_str(answer.event_or_content.get()).unwrap_or_else(|error| {
                tracing::warn!(%error, "the room's groups do not read");
                Content::default()
            }),
        )),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(Vec::new())
        }
        Err(error) => Err(ModerationError::Request(error.into())),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    fn group(name: &str, members: &[&str]) -> Group {
        Group {
            name: name.to_owned(),
            members: members.iter().map(|id| (*id).to_owned()).collect(),
        }
    }

    #[test]
    fn a_group_starts_with_its_first_member_and_ends_with_its_last() {
        let mut groups = vec![group("Raiders", &["@bob:x"])];
        assert!(change(&mut groups, "@amy:x", "Cooks", true).unwrap());
        assert!(change(&mut groups, "@amy:x", "raiders", true).unwrap());
        assert_eq!(
            groups,
            [
                group("Cooks", &["@amy:x"]),
                group("Raiders", &["@amy:x", "@bob:x"]),
            ]
        );
        assert!(change(&mut groups, "@amy:x", "Cooks", false).unwrap());
        assert_eq!(groups, [group("Raiders", &["@amy:x", "@bob:x"])]);
    }

    #[test]
    fn what_is_so_already_changes_nothing() {
        let mut groups = vec![group("Raiders", &["@bob:x"])];
        assert!(!change(&mut groups, "@bob:x", "Raiders", true).unwrap());
        assert!(!change(&mut groups, "@amy:x", "Raiders", false).unwrap());
        assert!(!change(&mut groups, "@amy:x", "Cooks", false).unwrap());
    }

    #[test]
    fn a_full_group_takes_nobody_else() {
        let ids: Vec<String> = (0..MOST_IN_GROUP).map(|at| format!("@p{at}:x")).collect();
        let mut groups = vec![Group {
            name: "All".to_owned(),
            members: ids,
        }];
        let refused = change(&mut groups, "@amy:x", "All", true);
        assert!(matches!(refused, Err(GroupsError::Full)));
    }

    #[test]
    fn content_from_elsewhere_is_put_in_order() {
        let content = Content {
            groups: vec![
                group("b", &["@z:x", "@a:x", "@z:x"]),
                group("empty", &[]),
                group(" ", &["@a:x"]),
                group("A", &["@a:x"]),
            ],
        };
        assert_eq!(
            groups_in(content),
            [group("A", &["@a:x"]), group("b", &["@a:x", "@z:x"])]
        );
    }
}
