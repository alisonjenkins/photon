//! What a call is about, as its people say in their memberships (spec 021 B34).
//!
//! No Matrix spec has a topic for a call, so it is a field of our own that other clients
//! ignore. In a membership, unlike in a state event of the room, anyone in the call may write
//! it, and it goes when the call ends.

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// How much of a topic is kept, in characters.
pub const MAX_TOPIC: usize = 100;

/// A call's topic and when it was written: the one written last counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallTopic {
    text: Box<str>,
    at_ms: u64,
}

impl CallTopic {
    /// `text` on one line and no longer than [`MAX_TOPIC`], written at `at_ms`, a Unix time.
    /// Empty text takes the topic before it away.
    #[must_use]
    pub fn new(text: &str, at_ms: u64) -> Self {
        let words: Vec<&str> = text
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|word| !word.is_empty())
            .collect();
        let text = words.join(" ").chars().take(MAX_TOPIC).collect::<String>().into();
        Self { text, at_ms }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub const fn at_ms(&self) -> u64 {
        self.at_ms
    }

    /// The topic a membership's content carries, if it has one that can be read.
    #[must_use]
    pub fn of(content: &Value) -> Option<Self> {
        let field = content.get(topic_field().as_str())?;
        let text = field.get("text")?.as_str()?;
        Some(Self::new(text, field.get("at")?.as_u64()?))
    }

    /// The field's value, as [`Self::of`] reads it.
    #[must_use]
    pub fn to_value(&self) -> Value {
        json!({ "text": self.text, "at": self.at_ms })
    }
}

/// The membership field that holds a [`CallTopic`].
#[must_use]
pub fn topic_field() -> String {
    extension_name("call_topic")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{CallTopic, MAX_TOPIC, topic_field};

    #[test]
    fn a_topic_reads_back_as_it_was_written() {
        let topic = CallTopic::new("Raid night", 7);
        let content = json!({ topic_field(): topic.to_value() });
        assert_eq!(CallTopic::of(&content), Some(topic));
    }

    #[test]
    fn what_others_write_is_cut_to_one_short_line() {
        let content = json!({ topic_field(): { "text": " a\n\u{7}b ", "at": 1 } });
        assert_eq!(CallTopic::of(&content), Some(CallTopic::new("a b", 1)));
        let long = CallTopic::new(&"é".repeat(1000), 1);
        assert_eq!(long.text().chars().count(), MAX_TOPIC);
    }

    #[test]
    fn a_field_of_another_shape_is_no_topic() {
        for field in [json!("Raid"), json!({ "text": "Raid" }), json!({ "text": 1, "at": 1 })] {
            assert_eq!(CallTopic::of(&json!({ topic_field(): field })), None);
        }
        assert_eq!(CallTopic::of(&json!({})), None);
    }
}
