//! A mark somebody draws on a shared screen, to show the others what they mean (spec 021 B38).
//!
//! No Matrix spec has one, so it is an extension under our own namespace, an Olm-encrypted
//! to-device message to each device in the call. Other clients ignore it, and send none.
//! Nothing takes a mark back: it fades by itself.

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// How far a point can be across the picture, or down it.
pub const ACROSS: u16 = 10_000;
/// The most points one mark has. More are not needed to follow a hand, and a message is small.
pub const MOST_POINTS: usize = 128;

/// A line over a shared picture, or a single point on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareMark {
    /// The device whose share it is on.
    pub user_id: String,
    pub device_id: String,
    /// Its points, each across and down the picture from the top left, of [`ACROSS`].
    pub line: Vec<(u16, u16)>,
}

impl ShareMark {
    /// The event type of the message.
    #[must_use]
    pub fn event_type() -> String {
        extension_name("call.share_mark")
    }

    /// What the message says, in the call in `room_id`.
    #[must_use]
    pub fn content(&self, room_id: &str) -> Value {
        json!({
            "room_id": room_id,
            "user_id": self.user_id,
            "device_id": self.device_id,
            "line": self.line,
        })
    }

    /// The mark `content` holds; `None` when it is malformed, has no points or too many, or
    /// one of them is outside the picture.
    #[must_use]
    pub fn read(content: &Value) -> Option<Self> {
        let text = |field| content.get(field)?.as_str().map(str::to_owned);
        let points = content.get("line")?.as_array()?;
        if points.is_empty() || points.len() > MOST_POINTS {
            return None;
        }
        let place = |value: Option<&Value>| {
            let place = u16::try_from(value?.as_u64()?).ok()?;
            (place <= ACROSS).then_some(place)
        };
        let line = points
            .iter()
            .map(|point| Some((place(point.get(0))?, place(point.get(1))?)))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            user_id: text("user_id")?,
            device_id: text("device_id")?,
            line,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(line: Vec<(u16, u16)>) -> ShareMark {
        ShareMark {
            user_id: "@bob:x".to_owned(),
            device_id: "PC".to_owned(),
            line,
        }
    }

    #[test]
    fn a_mark_reads_back_as_it_was_written() {
        let drawn = mark(vec![(0, 0), (5_000, 2_500), (ACROSS, ACROSS)]);
        let content = drawn.content("!call:x");
        assert_eq!(ShareMark::read(&content), Some(drawn));
        assert_eq!(content.get("room_id"), Some(&json!("!call:x")));
        assert_eq!(
            ShareMark::event_type(),
            "com.alisonjenkins.photon.call.share_mark"
        );
    }

    #[test]
    fn a_mark_that_makes_no_sense_is_refused() {
        let reads = |line| ShareMark::read(&mark(line).content("!call:x")).is_some();
        assert!(reads(vec![(1, 1); MOST_POINTS]));
        assert!(!reads(vec![(1, 1); MOST_POINTS + 1]), "too long");
        assert!(!reads(Vec::new()), "nothing drawn");
        assert!(!reads(vec![(0, ACROSS + 1)]), "off the picture");
        for line in [json!([[1]]), json!([[-1, 2]]), json!([[0.5, 2]]), json!("line")] {
            let content = json!({ "user_id": "@bob:x", "device_id": "PC", "line": line });
            assert_eq!(ShareMark::read(&content), None, "{content}");
        }
        assert_eq!(ShareMark::read(&json!({ "line": [[1, 2]] })), None, "on no share");
    }
}
