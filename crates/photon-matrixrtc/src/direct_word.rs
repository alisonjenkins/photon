//! Handing a file straight to somebody (spec 021 B78): the offer, the answer, and what the two
//! computers need to find each other.
//!
//! No Matrix spec has this, so it is an extension under our own namespace, an Olm-encrypted
//! to-device message straight to the other device. Olm says which device sent it, so nothing
//! in the message does. Other clients ignore it, and send none.
//!
//! The offer says nothing of where the sender is. The addresses go in [`DirectStep::Accept`]
//! and [`DirectStep::Answer`], after both people have said yes.

use std::fmt;

use serde_json::Value;
use serde_json::json;

use crate::namespace::extension_name;

/// The longest name of a file, in characters.
pub const LONGEST_NAME: usize = 255;
/// The longest id of an offer.
const LONGEST_ID: usize = 64;
/// The longest words the computers find each other with.
const LONGEST_WORDS: usize = 32 * 1024;

/// What a [`DirectWord`] says.
#[derive(Clone, PartialEq, Eq)]
pub enum DirectStep {
    /// The sender has this file for the person it tells.
    Offer { name: String, bytes: u64 },
    /// The sender takes the file, and says how to reach them.
    Accept { words: String },
    /// The one who offered says how to reach them.
    Answer { words: String },
    /// Another device of the same person took the file.
    Taken,
    /// The sender does not want the file, or no longer gives it.
    End,
}

// The name of a file and the addresses of a computer stay out of logs.
impl fmt::Debug for DirectStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Offer { .. } => "Offer",
            Self::Accept { .. } => "Accept",
            Self::Answer { .. } => "Answer",
            Self::Taken => "Taken",
            Self::End => "End",
        })
    }
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectWord {
    /// Names the offer; the one who makes it draws it.
    pub id: String,
    /// The chat of the two.
    pub room_id: String,
    pub step: DirectStep,
}

impl DirectWord {
    /// The event type of the message.
    #[must_use]
    pub fn event_type() -> String {
        extension_name("direct_file")
    }

    #[must_use]
    pub fn content(&self) -> Value {
        let Self { id, room_id, step } = self;
        match step {
            DirectStep::Offer { name, bytes } => {
                json!({ "room_id": room_id, "id": id, "step": "offer", "name": name, "bytes": bytes })
            }
            DirectStep::Accept { words } => {
                json!({ "room_id": room_id, "id": id, "step": "accept", "words": words })
            }
            DirectStep::Answer { words } => {
                json!({ "room_id": room_id, "id": id, "step": "answer", "words": words })
            }
            DirectStep::Taken => json!({ "room_id": room_id, "id": id, "step": "taken" }),
            DirectStep::End => json!({ "room_id": room_id, "id": id, "step": "end" }),
        }
    }

    /// The word `content` holds; `None` when any of it is malformed.
    #[must_use]
    pub fn read(content: &Value) -> Option<Self> {
        let text = |field, longest| {
            let text = content.get(field)?.as_str()?;
            (!text.is_empty() && text.len() <= longest).then(|| text.to_owned())
        };
        let step = match content.get("step")?.as_str()? {
            "offer" => DirectStep::Offer {
                name: text("name", LONGEST_NAME * 4)
                    .filter(|name| name.chars().count() <= LONGEST_NAME)?,
                bytes: content.get("bytes")?.as_u64().filter(|bytes| *bytes > 0)?,
            },
            "accept" => DirectStep::Accept {
                words: text("words", LONGEST_WORDS)?,
            },
            "answer" => DirectStep::Answer {
                words: text("words", LONGEST_WORDS)?,
            },
            "taken" => DirectStep::Taken,
            "end" => DirectStep::End,
            _ => return None,
        };
        Some(Self {
            id: text("id", LONGEST_ID)?,
            room_id: text("room_id", LONGEST_NAME)?,
            step,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_comes_out_as_it_went_in() {
        let words = || "v=0".to_owned();
        for step in [
            DirectStep::Offer {
                name: "game.zip".to_owned(),
                bytes: 5_000_000_000,
            },
            DirectStep::Accept { words: words() },
            DirectStep::Answer { words: words() },
            DirectStep::Taken,
            DirectStep::End,
        ] {
            let word = DirectWord {
                id: "a1".to_owned(),
                room_id: "!chat:example.org".to_owned(),
                step,
            };
            assert_eq!(DirectWord::read(&word.content()), Some(word));
        }
        assert!(DirectWord::event_type().ends_with(".direct_file"));
    }

    #[test]
    fn a_malformed_word_says_nothing() {
        let offer = json!({
            "room_id": "!chat:example.org", "id": "a1", "step": "offer",
            "name": "game.zip", "bytes": 7,
        });
        assert!(DirectWord::read(&offer).is_some());
        for (field, wrong) in [
            ("id", json!("")),
            ("id", json!("a".repeat(LONGEST_ID + 1))),
            ("step", json!("jump")),
            ("name", json!("n".repeat(LONGEST_NAME + 1))),
            ("bytes", json!(0)),
            ("bytes", json!(-1)),
            ("room_id", Value::Null),
        ] {
            let mut content = offer.clone();
            if let Some(value) = content.get_mut(field) {
                *value = wrong;
            }
            assert_eq!(DirectWord::read(&content), None, "{field}");
        }
    }

    #[test]
    fn a_log_does_not_show_what_a_word_holds() {
        let step = DirectStep::Offer {
            name: "secret.txt".to_owned(),
            bytes: 1,
        };
        assert_eq!(format!("{step:?}"), "Offer");
    }
}
