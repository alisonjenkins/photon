//! The stage of a call (spec 021 B24): while a room has one, only its moderators and those they
//! let speak are heard.
//!
//! It is a state event of the room under our own namespace, so the homeserver lets only people
//! change it whom the room lets change its state. Every Photon in the call then plays the
//! voices of the speakers alone. Other clients know nothing of it.

use std::collections::BTreeSet;

use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use futures_util::StreamExt;
use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::serde::Raw;
use photon_matrixrtc::namespace::extension_name;
use serde_json::Value;
use serde_json::json;

use crate::SignedIn;

/// More people than this are not let speak by name: an event has to fit in 64 KiB.
const MOST: usize = 200;
/// What says who may change the state of a room.
const POWER_LEVELS: &str = "m.room.power_levels";

/// Who may speak in the call of a room.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallStage {
    /// The call has a stage. Without one everybody speaks.
    pub on: bool,
    /// The people let speak by name.
    pub invited: BTreeSet<String>,
    /// The people who may change the stage. They always speak.
    pub hosts: BTreeSet<String>,
}

impl CallStage {
    /// Whether `user_id` is heard.
    #[must_use]
    pub fn hears(&self, user_id: &str) -> bool {
        !self.on || self.invited.contains(user_id) || self.hosts.contains(user_id)
    }
}

/// Why the stage did not change.
#[derive(Debug, thiserror::Error)]
pub enum CallStageError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("no more than {MOST} people can be let speak")]
    TooMany,
    #[error("the stage of the call could not be changed")]
    Request(#[source] Box<matrix_sdk::Error>),
}

/// The type of the event that says who may speak.
fn event_type() -> String {
    extension_name("call.stage")
}

fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, CallStageError> {
    RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| CallStageError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// Give the call of `room_id` a stage on which `invited` may speak beside its hosts, or take
/// the stage away.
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
#[tracing::instrument(name = "call.set_stage", skip_all, fields(session_id = %signed_in.session_id, room_id, on = invited.is_some()))]
pub async fn set_call_stage(
    signed_in: &SignedIn,
    room_id: &str,
    invited: Option<BTreeSet<String>>,
) -> Result<(), CallStageError> {
    let room = room_of(signed_in, room_id)?;
    let content = content_of(invited.as_ref())?;
    room.send_state_event_raw(&event_type(), "", content)
        .await
        .map_err(|error| CallStageError::Request(Box::new(error)))?;
    Ok(())
}

fn content_of(invited: Option<&BTreeSet<String>>) -> Result<Value, CallStageError> {
    match invited {
        Some(invited) if invited.len() > MOST => Err(CallStageError::TooMany),
        Some(invited) => Ok(json!({ "on": true, "speakers": invited })),
        None => Ok(json!({ "on": false })),
    }
}

/// Tells `tell` the stage of the call in `room_id` now and after each change, until nobody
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
pub async fn follow_call_stage(
    signed_in: &SignedIn,
    room_id: &str,
    tell: UnboundedSender<CallStage>,
) -> Result<(), CallStageError> {
    let room = room_of(signed_in, room_id)?;
    let (wake, mut wakes) = unbounded();
    let client = &signed_in.client;
    let handle =
        client.add_room_event_handler(room.room_id(), move |raw: Raw<AnySyncStateEvent>| {
            let wake = wake.clone();
            async move {
                let kind = raw.get_field::<String>("type").ok().flatten();
                if kind.is_some_and(|kind| kind == POWER_LEVELS || kind == event_type()) {
                    // Closed once nobody follows; the handler goes with it.
                    let _ = wake.unbounded_send(());
                }
            }
        });
    // Set before the first reading, so that no change falls between.
    let _handler = client.event_handler_drop_guard(handle);
    loop {
        if let Some(stage) = read(&room).await
            && tell.unbounded_send(stage).is_err()
        {
            return Ok(());
        }
        if wakes.next().await.is_none() {
            return Ok(());
        }
        while wakes.try_recv().is_ok() {}
    }
}

/// The stage as the homeserver has it: sync brings its changes, but not what an extension of
/// ours kept in a room's state from before. `None` when it cannot be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn read(room: &Room) -> Option<CallStage> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(event_type()),
        String::new(),
    );
    let content = match room.client().send(request).await {
        Ok(response) => serde_json::from_str::<Value>(response.event_or_content.get()).ok(),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => None,
        Err(error) => {
            tracing::warn!(%error, "the stage of the call could not be read");
            return None;
        }
    };
    let levels = room.power_levels_or_default().await;
    let creators = room.creators().unwrap_or_default();
    Some(stage_of(content.as_ref(), &levels, &creators))
}

/// The stage `content` says, in a room with these `levels`.
fn stage_of(
    content: Option<&Value>,
    levels: &RoomPowerLevels,
    creators: &[OwnedUserId],
) -> CallStage {
    let on = content
        .and_then(|content| content.get("on")?.as_bool())
        .unwrap_or(false);
    let invited = content
        .filter(|_| on)
        .and_then(|content| content.get("speakers")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(MOST)
        .map(ToOwned::to_owned)
        .collect();
    let may = |user: &&OwnedUserId| hosts(levels, user);
    CallStage {
        on,
        invited,
        hosts: levels
            .users
            .keys()
            .chain(creators)
            .filter(may)
            .map(ToString::to_string)
            .collect(),
    }
}

/// Whether `user` may change the stage.
fn hosts(levels: &RoomPowerLevels, user: &UserId) -> bool {
    levels.user_can_send_state(user, StateEventType::from(event_type()))
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsSource;
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;

    use super::*;

    fn levels() -> RoomPowerLevels {
        let content = json!({ "users": { "@amy:x": 100, "@bob:x": 50, "@cat:x": 10 } });
        let content = serde_json::from_value(content).expect("power levels");
        let source = RoomPowerLevelsSource::Original(content);
        RoomPowerLevels::new(source, &AuthorizationRules::V11, Vec::new())
    }

    fn people(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn on_a_stage_hosts_and_those_they_let_speak_are_heard() {
        let invited = people(&["@dan:x"]);
        let content = content_of(Some(&invited)).expect("few enough");
        let stage = stage_of(Some(&content), &levels(), &[]);
        assert_eq!(stage.invited, invited);
        assert_eq!(stage.hosts, people(&["@amy:x", "@bob:x"]));
        for (user, heard) in [
            ("@amy:x", true),
            ("@dan:x", true),
            ("@cat:x", false),
            ("@eve:x", false),
        ] {
            assert_eq!(stage.hears(user), heard, "{user}");
        }
    }

    #[test]
    fn without_a_stage_everybody_is_heard() {
        let off = content_of(None).expect("nobody is named");
        let strange = json!({ "on": "yes", "speakers": 7 });
        for content in [None, Some(&off), Some(&strange)] {
            let stage = stage_of(content, &levels(), &[]);
            assert!(!stage.on && stage.hears("@eve:x"));
            assert!(!stage.hosts.is_empty(), "who may set one up is known");
        }
    }

    #[test]
    fn the_event_stays_small() {
        let crowd: BTreeSet<_> = (0..=MOST).map(|number| format!("@{number}:x")).collect();
        assert!(matches!(
            content_of(Some(&crowd)),
            Err(CallStageError::TooMany)
        ));
        let content = json!({ "on": true, "speakers": crowd });
        assert_eq!(stage_of(Some(&content), &levels(), &[]).invited.len(), MOST);
    }
}
