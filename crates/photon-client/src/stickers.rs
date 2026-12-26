//! Sending a sticker of a pack (MSC2545).

use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::events::relation::InReplyTo;
use matrix_sdk::ruma::events::relation::Reply;
use matrix_sdk::ruma::events::relation::Thread;
use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::ruma::events::sticker::StickerEventContent;

use crate::CustomEmoji;
use crate::TimelineError;

/// What a pack says of a picture, which is sent along so that others know its shape at once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StickerInfo {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: Option<u32>,
    pub mimetype: Option<String>,
}

/// A sticker to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingSticker {
    pub room_id: String,
    pub sticker: CustomEmoji,
    pub info: StickerInfo,
    /// The first message of the thread it goes to.
    pub thread_root: Option<String>,
    /// The message it answers.
    pub in_reply_to: Option<String>,
}

/// The event that sends `sticker`.
///
/// # Errors
/// [`TimelineError::InvalidEventId`] when what it answers, or its thread, is not an event id.
#[allow(clippy::result_large_err, reason = "the error every timeline call returns")]
pub fn sticker_content(sticker: &OutgoingSticker) -> Result<StickerEventContent, TimelineError> {
    let mut info = ImageInfo::new();
    info.width = sticker.info.width.map(UInt::from);
    info.height = sticker.info.height.map(UInt::from);
    info.size = sticker.info.bytes.map(UInt::from);
    info.mimetype.clone_from(&sticker.info.mimetype);
    let address = OwnedMxcUri::from(sticker.sticker.address.as_str());
    let mut content = StickerEventContent::new(sticker.sticker.says.clone(), info, address);
    let root = sticker.thread_root.as_deref().map(event_id).transpose()?;
    let answered = sticker.in_reply_to.as_deref().map(event_id).transpose()?;
    content.relates_to = match (root, answered) {
        (Some(root), Some(answered)) => Some(Relation::Thread(Thread::reply(root, answered))),
        (Some(root), None) => Some(Relation::Thread(Thread::plain(root.clone(), root))),
        (None, Some(answered)) => Some(Relation::Reply(Reply::new(InReplyTo::new(answered)))),
        (None, None) => None,
    };
    Ok(content)
}

#[allow(clippy::result_large_err, reason = "the error every timeline call returns")]
fn event_id(text: &str) -> Result<OwnedEventId, TimelineError> {
    EventId::parse(text).map_err(|source| TimelineError::InvalidEventId {
        event_id: text.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use serde_json::Value;
    use serde_json::json;

    use super::*;

    fn sent(thread_root: Option<&str>, in_reply_to: Option<&str>) -> Value {
        let content = sticker_content(&OutgoingSticker {
            room_id: "!a:x.org".to_owned(),
            sticker: CustomEmoji {
                address: "mxc://x.org/wave".to_owned(),
                name: "wave".to_owned(),
                says: "a wave".to_owned(),
            },
            info: StickerInfo {
                width: Some(256),
                height: None,
                bytes: Some(1000),
                mimetype: Some("image/webp".to_owned()),
            },
            thread_root: thread_root.map(ToOwned::to_owned),
            in_reply_to: in_reply_to.map(ToOwned::to_owned),
        });
        serde_json::to_value(content.expect("ids")).expect("json")
    }

    #[test]
    fn a_sticker_says_what_it_shows_and_where_it_is() {
        let expected = json!({
            "body": "a wave",
            "url": "mxc://x.org/wave",
            "info": { "w": 256, "size": 1000, "mimetype": "image/webp" },
        });
        assert_eq!(sent(None, None), expected);
    }

    #[test]
    fn a_sticker_can_answer_a_message_and_be_in_a_thread() {
        let of = |sent: &Value, at: &str| sent.pointer(at).cloned();
        let answer = "/m.relates_to/m.in_reply_to/event_id";
        assert_eq!(of(&sent(None, Some("$b")), answer), Some(json!("$b")));
        let thread = sent(Some("$a"), None);
        assert_eq!(of(&thread, "/m.relates_to/event_id"), Some(json!("$a")));
        assert_eq!(of(&thread, "/m.relates_to/rel_type"), Some(json!("m.thread")));
        assert_eq!(of(&thread, "/m.relates_to/is_falling_back"), Some(json!(true)));
        let both = sent(Some("$a"), Some("$b"));
        assert_eq!(of(&both, answer), Some(json!("$b")));
        assert_eq!(of(&both, "/m.relates_to/is_falling_back"), None);
    }
}
