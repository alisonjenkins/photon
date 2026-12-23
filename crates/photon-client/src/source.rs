//! The JSON a message came as, for reading.

use std::fmt::Write as _;

use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk_ui::timeline::Timeline;

use crate::TimelineError;

/// A message as its sender's client wrote it, decrypted when it came encrypted.
#[derive(Clone, PartialEq, Eq)]
pub struct MessageSource {
    /// The message as first sent, as indented JSON.
    pub original: String,
    /// Its newest edit, when it was edited.
    pub edit: Option<String>,
}

// What people write stays out of logs.
impl std::fmt::Debug for MessageSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageSource")
            .field("original", &self.original.len())
            .field("edit", &self.edit.as_ref().map(String::len))
            .finish()
    }
}

/// The source of the message `event_id` of `timeline`.
pub async fn message_source(
    timeline: &Timeline,
    event_id: &str,
) -> Result<MessageSource, TimelineError> {
    let event = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
        event_id: event_id.to_owned(),
        source,
    })?;
    let item = timeline.item_by_event_id(&event).await;
    item.as_ref()
        .and_then(|item| {
            Some(MessageSource {
                original: indented(item.original_json()?),
                edit: item.latest_edit_json().map(indented),
            })
        })
        .ok_or_else(|| TimelineError::NoSource {
            room_id: timeline.room().room_id().to_string(),
            event_id: event_id.to_owned(),
        })
}

/// `raw` on indented lines, or as it came when it is not JSON.
fn indented<T>(raw: &Raw<T>) -> String {
    let text = raw.json().get();
    let json = serde_json::from_str::<serde_json::Value>(text)
        .and_then(|value| serde_json::to_string_pretty(&value))
        .unwrap_or_else(|_| text.to_owned());
    spelled_out(&json)
}

/// `json` with the characters that show as nothing, or turn the text around, written as JSON
/// escapes: whoever reads a source wants to see them.
fn spelled_out(json: &str) -> String {
    let mut shown = String::with_capacity(json.len());
    for letter in json.chars() {
        if is_unseen(letter) {
            for unit in letter.encode_utf16(&mut [0; 2]) {
                // Writing to a `String` cannot fail.
                let _ = write!(shown, "\\u{unit:04x}");
            }
        } else {
            shown.push(letter);
        }
    }
    shown
}

const fn is_unseen(letter: char) -> bool {
    matches!(
        letter,
        '\u{7f}'..='\u{9f}'
            | '\u{ad}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_nobody_can_see_are_spelled_out_and_words_are_not() {
        assert_eq!(spelled_out("\"é 日本 👍\"\n"), "\"é 日本 👍\"\n");
        assert_eq!(
            spelled_out("safe\u{202e}gpj.exe\u{200b}\u{e0041}"),
            "safe\\u202egpj.exe\\u200b\\udb40\\udc41"
        );
    }

    #[test]
    fn a_source_is_indented_and_reads_back_as_the_same_json() {
        let raw = Raw::<()>::from_json_string("{\"a\":{\"b\":\"x\u{202e}y\"}}".to_owned());
        let shown = raw.map(|raw| indented(&raw)).unwrap_or_default();
        assert_eq!(shown, "{\n  \"a\": {\n    \"b\": \"x\\u202ey\"\n  }\n}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&shown).ok(),
            Some(serde_json::json!({ "a": { "b": "x\u{202e}y" } }))
        );
    }
}
