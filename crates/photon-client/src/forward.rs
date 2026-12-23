//! Forwarding a message: the same content, sent afresh to another room.

use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk_ui::timeline::Timeline;
use matrix_sdk_ui::timeline::TimelineItemContent;

use crate::TimelineError;

/// What forwarding a message that says `message` sends.
///
/// It is the same words, picture or file, but answers nothing, is outside any thread, and
/// notifies nobody it mentioned, who may not even be in the other room.
#[must_use]
pub fn forwarded_content(message: MessageType) -> RoomMessageEventContent {
    RoomMessageEventContent::new(message).add_mentions(Mentions::new())
}

/// What to send so that `content` shows in another room; `None` for what is no message.
fn again(content: &TimelineItemContent) -> Option<AnyMessageLikeEventContent> {
    if let Some(message) = content.as_message() {
        let message = forwarded_content(message.msgtype().clone());
        return Some(AnyMessageLikeEventContent::RoomMessage(message));
    }
    let mut sticker = content.as_sticker()?.content().clone();
    sticker.relates_to = None;
    Some(AnyMessageLikeEventContent::Sticker(sticker))
}

/// Queue the message `event_id` of `timeline` to be sent to the room `to`.
pub async fn forward(timeline: &Timeline, event_id: &str, to: &str) -> Result<(), TimelineError> {
    let from = timeline.room();
    let event = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
        event_id: event_id.to_owned(),
        source,
    })?;
    let to_id = RoomId::parse(to).map_err(|source| TimelineError::InvalidRoomId {
        room_id: to.to_owned(),
        source,
    })?;
    let target = from
        .client()
        .get_room(&to_id)
        .ok_or_else(|| TimelineError::UnknownRoom {
            room_id: to.to_owned(),
        })?;
    // The timeline's item is the message as it reads now, with its edits applied.
    let item = timeline.item_by_event_id(&event).await;
    let content = item
        .as_ref()
        .and_then(|item| again(item.content()))
        .ok_or_else(|| TimelineError::NotAMessage {
            room_id: from.room_id().to_string(),
            event_id: event_id.to_owned(),
        })?;
    target
        .send_queue()
        .send(content)
        .await
        .map(|_handle| ())
        .map_err(|source| TimelineError::Forward {
            room_id: to.to_owned(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::serde::JsonObject;

    use super::*;

    #[test]
    #[allow(clippy::expect_used, reason = "a test that cannot serialise should stop")]
    fn a_forwarded_message_keeps_its_words_and_drops_who_it_answered_and_mentioned() {
        let words = "<a href=\"https://matrix.to/#/@bob:example.org\">Bob</a>: lunch?";
        let content = forwarded_content(MessageType::text_html("Bob: lunch?", words));
        let json = serde_json::to_value(&content).expect("content is JSON");
        let json: JsonObject = serde_json::from_value(json).expect("an object");
        assert_eq!(json.get("body"), Some(&"Bob: lunch?".into()));
        assert_eq!(json.get("formatted_body"), Some(&words.into()));
        assert_eq!(json.get("m.mentions"), Some(&serde_json::json!({})));
        assert_eq!(json.get("m.relates_to"), None);
    }
}
