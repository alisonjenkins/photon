//! The breakout rooms of a call (spec 021 B25): its people in groups, each of which hears its own
//! people alone.
//!
//! They are a state event of the room under our own namespace, so the homeserver lets only
//! people change them whom the room lets change its state. Everybody stays in the one call, so
//! this keeps groups apart, not secrets: another client plays everybody.

use futures_channel::mpsc::UnboundedSender;
use photon_matrixrtc::namespace::extension_name;
use serde_json::Value;
use serde_json::json;

use crate::SignedIn;
use crate::call_stage::CallStageError;
use crate::call_stage::room_of;
use crate::room_extension::RoomExtension;

/// No more groups than this are read.
const MOST_GROUPS: usize = 16;
/// No more people than this are read: an event has to fit in 64 KiB.
const MOST_PEOPLE: usize = 200;

/// The groups of the call of a room; none while everybody is together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallGroups {
    /// The people of each group. Who is in none is with the others who are in none.
    pub groups: Vec<Vec<String>>,
    /// When everybody comes back, in milliseconds since the Unix epoch.
    pub ends_ms: Option<u64>,
}

fn event_type() -> String {
    extension_name("call.groups")
}

/// Put the people of the call of `room_id` in these groups.
///
/// # Errors
/// [`CallStageError::UnknownRoom`] for a room this account does not know;
/// [`CallStageError::TooMany`] for more people than fit in the event;
/// [`CallStageError::Request`] when the homeserver refuses, as it does whoever may not change
/// the state of the room.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "call.set_groups", skip_all, fields(session_id = %signed_in.session_id, room_id, groups = groups.groups.len()))]
pub async fn set_call_groups(
    signed_in: &SignedIn,
    room_id: &str,
    groups: &CallGroups,
) -> Result<(), CallStageError> {
    let room = room_of(signed_in, room_id)?;
    let people: usize = groups.groups.iter().map(Vec::len).sum();
    if people > MOST_PEOPLE || groups.groups.len() > MOST_GROUPS {
        return Err(CallStageError::TooMany);
    }
    room.send_state_event_raw(&event_type(), "", content_of(groups))
        .await
        .map_err(|error| CallStageError::Request(Box::new(error)))?;
    Ok(())
}

/// Tells `tell` the groups of the call in `room_id` now and after each change, until nobody
/// hears it any more.
///
/// # Errors
/// [`CallStageError::UnknownRoom`] for a room this account does not know.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn follow_call_groups(
    signed_in: &SignedIn,
    room_id: &str,
    tell: UnboundedSender<CallGroups>,
) -> Result<(), CallStageError> {
    let room = room_of(signed_in, room_id)?;
    let mut state = RoomExtension::follow(&room, event_type());
    loop {
        if let Ok(content) = state.read().await
            && tell
                .unbounded_send(content.as_ref().map(groups_of).unwrap_or_default())
                .is_err()
        {
            return Ok(());
        }
        state.changed().await;
    }
}

fn content_of(groups: &CallGroups) -> Value {
    json!({ "groups": groups.groups, "ends": groups.ends_ms })
}

/// The groups `content` says; who is in two is in the first.
fn groups_of(content: &Value) -> CallGroups {
    let mut seen = std::collections::BTreeSet::new();
    let groups = content.get("groups").and_then(Value::as_array);
    let people = |group: &Value| {
        let people = group.as_array().into_iter().flatten();
        people
            .filter_map(Value::as_str)
            .filter(|user| seen.len() < MOST_PEOPLE && seen.insert((*user).to_owned()))
            .map(ToOwned::to_owned)
            .collect()
    };
    CallGroups {
        groups: groups
            .into_iter()
            .flatten()
            .take(MOST_GROUPS)
            .map(people)
            .collect(),
        ends_ms: content.get("ends").and_then(Value::as_u64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn groups_read_as_they_were_written() {
        let groups = CallGroups {
            groups: vec![group(&["@amy:x", "@bob:x"]), group(&[]), group(&["@cat:x"])],
            ends_ms: Some(1_700_000_000_000),
        };
        assert_eq!(groups_of(&content_of(&groups)), groups);
        let together = CallGroups::default();
        assert_eq!(groups_of(&content_of(&together)), together);
    }

    #[test]
    fn what_makes_no_sense_puts_nobody_in_two_groups_or_anywhere() {
        let content =
            json!({ "groups": [["@amy:x", 7], "x", ["@amy:x", "@bob:x"]], "ends": "soon" });
        let groups = groups_of(&content);
        assert_eq!(
            groups.groups,
            [group(&["@amy:x"]), group(&[]), group(&["@bob:x"])]
        );
        assert_eq!(groups.ends_ms, None);
        assert_eq!(groups_of(&json!({})), CallGroups::default());
        let crowd: Vec<_> = (0..500)
            .map(|number| vec![format!("@{number}:x")])
            .collect();
        assert_eq!(
            groups_of(&json!({ "groups": crowd })).groups.len(),
            MOST_GROUPS
        );
    }
}
