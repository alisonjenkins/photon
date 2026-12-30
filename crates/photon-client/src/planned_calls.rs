//! Calls planned for a time.
//!
//! A plan is a text message that says when in words, so every client shows it, with the
//! same facts beside the words in a field of our own. No Matrix spec covers planned calls yet.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::send_queue::RoomSendQueueStorageError;
use serde::Deserialize;
use serde::Serialize;
use serde_json::json;

use crate::TimelineError;

/// The field of the message that holds the plan. Never change it: messages in rooms have it.
pub const PLANNED_CALL_FIELD: &str = photon_types::extension_name!("planned_call");

/// A call planned for a time. Whoever wrote the message can claim anything here.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCall {
    /// What it is about.
    pub title: String,
    /// When it starts, in milliseconds since the Unix epoch.
    pub starts_ms: u64,
    /// How long it should take.
    pub minutes: u32,
}

// What people write stays out of logs.
impl std::fmt::Debug for PlannedCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlannedCall")
            .field("starts_ms", &self.starts_ms)
            .field("minutes", &self.minutes)
            .finish_non_exhaustive()
    }
}

/// The content of the message that plans `plan`, which other clients show as `words`.
#[must_use]
pub fn planned_call_content(plan: &PlannedCall, words: &str) -> serde_json::Value {
    json!({
        "msgtype": "m.text",
        "body": words,
        // A title such as "@room" asks nobody by itself.
        "m.mentions": {},
        PLANNED_CALL_FIELD: plan,
    })
}

/// The call that the message `event` plans, if it plans one.
#[must_use]
pub fn planned_call_in(event: &Raw<AnySyncTimelineEvent>) -> Option<PlannedCall> {
    // Every message on screen passes here, and next to none has the field.
    if !event.json().get().contains(PLANNED_CALL_FIELD) {
        return None;
    }
    let mut content = event
        .get_field::<serde_json::Map<String, serde_json::Value>>("content")
        .ok()??;
    serde_json::from_value(content.remove(PLANNED_CALL_FIELD)?).ok()
}

/// Send `plan` to `room`, as `words` for other clients. It shows at once as a local echo.
pub async fn plan(room: &Room, plan: &PlannedCall, words: &str) -> Result<(), TimelineError> {
    let failed = |source| TimelineError::PlanCall {
        room_id: room.room_id().to_string(),
        source,
    };
    let content = Raw::new(&planned_call_content(plan, words))
        .map_err(|error| failed(RoomSendQueueStorageError::JsonSerialization(error).into()))?
        .cast_unchecked::<AnyMessageLikeEventContent>();
    room.send_queue()
        .send_raw(content, "m.room.message".to_owned())
        .await
        .map(|_handle| ())
        .map_err(failed)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn standup() -> PlannedCall {
        PlannedCall {
            title: "Standup".to_owned(),
            starts_ms: 1_774_711_800_000,
            minutes: 15,
        }
    }

    fn message(content: &serde_json::Value) -> Raw<AnySyncTimelineEvent> {
        Raw::new(&json!({"type": "m.room.message", "content": content}))
            .expect("JSON")
            .cast_unchecked()
    }

    #[test]
    fn a_plan_is_read_back_and_other_clients_get_words_that_mention_nobody() {
        let content = planned_call_content(&standup(), "Standup on Saturday");
        assert_eq!(content.get("msgtype"), Some(&json!("m.text")));
        assert_eq!(content.get("body"), Some(&json!("Standup on Saturday")));
        assert_eq!(content.get("m.mentions"), Some(&json!({})));
        assert_eq!(planned_call_in(&message(&content)), Some(standup()));
    }

    #[test]
    fn words_that_name_the_field_and_broken_plans_are_ordinary_messages() {
        let says = json!({"msgtype": "m.text", "body": PLANNED_CALL_FIELD});
        assert_eq!(planned_call_in(&message(&says)), None);
        let broken = json!({
            "msgtype": "m.text",
            "body": "x",
            PLANNED_CALL_FIELD: {"title": "x", "starts_ms": -5, "minutes": 15},
        });
        assert_eq!(planned_call_in(&message(&broken)), None);
    }
}
