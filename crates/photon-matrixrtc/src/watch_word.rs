//! Watching a video of the chat together in a call (spec 021 B23): which one, and how far
//! into it everybody is.
//!
//! No Matrix spec has this, so it is an extension under our own namespace, an Olm-encrypted
//! to-device message to each device in the call. It names the message the video came in and
//! holds nothing of the video. Other clients ignore it, and send none.

use std::time::Duration;

use serde_json::{Value, json};

use crate::namespace::extension_name;

/// The longest event id taken: Matrix allows no longer one.
const LONGEST_ID: usize = 255;
/// The furthest into a video one can be: more is a mistake or mischief.
const FURTHEST: Duration = Duration::from_hours(24);

/// How the video is to play for everybody who watches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Showing {
    /// The message the video came in, in the room of the call.
    pub event_id: String,
    pub playing: bool,
    /// How far into the video it was when this was sent.
    pub at: Duration,
}

/// A device in the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub user_id: String,
    pub device_id: String,
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchWord {
    /// Counts what was done to the video, by anyone: the highest is how it stands.
    pub turn: u64,
    /// `None` once the watching is over for everybody.
    pub showing: Option<Showing>,
    /// Who showed the video first, for those who were not there then. `None` from a Photon
    /// that does not say.
    pub host: Option<Host>,
}

impl WatchWord {
    /// The event type of the message.
    #[must_use]
    pub fn event_type() -> String {
        extension_name("call.watch_together")
    }

    /// What the message says, in the call in `room_id`.
    #[must_use]
    pub fn content(&self, room_id: &str) -> Value {
        let showing = self.showing.as_ref().map(|showing| {
            json!({
                "event_id": showing.event_id,
                "playing": showing.playing,
                "at": u64::try_from(showing.at.as_millis()).unwrap_or(u64::MAX),
            })
        });
        let host = self.host.as_ref();
        let host =
            host.map(|host| json!({ "user_id": host.user_id, "device_id": host.device_id }));
        json!({ "room_id": room_id, "turn": self.turn, "showing": showing, "host": host })
    }

    /// The word `content` holds for the call in `room_id`; `None` when it is for another call or
    /// malformed.
    #[must_use]
    pub fn read(content: &Value, room_id: &str) -> Option<Self> {
        if content.get("room_id")?.as_str()? != room_id {
            return None;
        }
        let showing = match content.get("showing")? {
            Value::Null => None,
            showing => Some(read_showing(showing)?),
        };
        Some(Self {
            turn: content.get("turn")?.as_u64()?,
            showing,
            host: content.get("host").and_then(read_host),
        })
    }
}

fn read_host(content: &Value) -> Option<Host> {
    Some(Host {
        user_id: content.get("user_id")?.as_str()?.to_owned(),
        device_id: content.get("device_id")?.as_str()?.to_owned(),
    })
}

fn read_showing(content: &Value) -> Option<Showing> {
    let event_id = content.get("event_id")?.as_str()?;
    if !event_id.starts_with('$') || event_id.len() > LONGEST_ID {
        return None;
    }
    let at = Duration::from_millis(content.get("at")?.as_u64()?);
    let playing = content.get("playing")?.as_bool()?;
    (at <= FURTHEST).then(|| Showing {
        event_id: event_id.to_owned(),
        playing,
        at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";

    fn showing() -> Value {
        json!({ "event_id": "$video", "playing": true, "at": 61_500 })
    }

    #[test]
    fn a_word_comes_out_as_it_went_in() {
        let showing = Showing {
            event_id: "$video".to_owned(),
            playing: true,
            at: Duration::from_millis(61_500),
        };
        let host = Host {
            user_id: "@amy:example.org".to_owned(),
            device_id: "AMY".to_owned(),
        };
        for (showing, host) in [(Some(showing), Some(host)), (None, None)] {
            let word = WatchWord {
                turn: 7,
                showing,
                host,
            };
            assert_eq!(WatchWord::read(&word.content(ROOM), ROOM), Some(word));
        }
        assert!(WatchWord::event_type().ends_with(".call.watch_together"));
    }

    #[test]
    fn a_word_for_another_call_says_nothing() {
        let word = WatchWord {
            turn: 1,
            showing: None,
            host: None,
        };
        assert_eq!(WatchWord::read(&word.content("!other:example.org"), ROOM), None);
    }

    #[test]
    fn a_malformed_word_says_nothing() {
        let read = |showing: Value, turn: Value| {
            let content = json!({ "room_id": ROOM, "turn": turn, "showing": showing });
            WatchWord::read(&content, ROOM)
        };
        assert!(read(showing(), json!(1)).is_some());
        assert_eq!(read(showing(), json!(-1)), None);
        let day = json!(24_u32 * 60 * 60 * 1000 + 1);
        for (field, wrong) in [
            ("event_id", json!("video")),
            ("event_id", json!(format!("${}", "v".repeat(LONGEST_ID)))),
            ("event_id", Value::Null),
            ("playing", json!("yes")),
            ("at", json!(-1)),
            ("at", day),
        ] {
            let mut showing = showing();
            if let Some(value) = showing.get_mut(field) {
                *value = wrong;
            }
            assert_eq!(read(showing, json!(1)), None, "{field}");
        }
        assert_eq!(WatchWord::read(&Value::Null, ROOM), None);
    }
}
