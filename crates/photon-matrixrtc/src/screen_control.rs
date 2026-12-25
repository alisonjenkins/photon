//! Using the mouse and keyboard of somebody who shares a whole screen (spec 021 B41): asking,
//! the answer, and what is done with them.
//!
//! No Matrix spec has this, so it is an extension under our own namespace, an Olm-encrypted
//! to-device message straight to the other device. Olm says which device sent it, so nothing
//! in the message does. Other clients ignore it, and send none.

use photon_types::screen_act::{ACROSS, LAST_KEY, NOTCH, PointerButton, ScreenAct};
use serde_json::{Value, json};

use crate::namespace::extension_name;

/// The furthest one scroll goes: more is a mistake or mischief.
const FURTHEST: i16 = 50 * NOTCH;
/// The most acts one message holds.
pub const MOST_ACTS: usize = 128;

/// The number of `button` in a message.
fn number_of(button: PointerButton) -> usize {
    let mut buttons = PointerButton::ALL.iter();
    buttons.position(|other| *other == button).unwrap_or(0)
}

fn content_of(act: ScreenAct) -> Value {
    match act {
        ScreenAct::Move(x, y) => json!(["m", x, y]),
        ScreenAct::Button { button, down } => json!(["b", number_of(button), down]),
        ScreenAct::Scroll(x, y) => {
            let far = |by: i16| by.clamp(-FURTHEST, FURTHEST);
            json!(["s", far(x), far(y)])
        }
        ScreenAct::Key { code, down } => json!(["k", code, down]),
    }
}

fn read_act(content: &Value) -> Option<ScreenAct> {
    let place = |at: usize| {
        let place = u16::try_from(content.get(at)?.as_u64()?).ok()?;
        (place <= ACROSS).then_some(place)
    };
    let far = |at: usize| {
        let far = i16::try_from(content.get(at)?.as_i64()?).ok()?;
        (-FURTHEST..=FURTHEST).contains(&far).then_some(far)
    };
    let number = || u16::try_from(content.get(1)?.as_u64()?).ok();
    let down = || content.get(2)?.as_bool();
    match content.get(0)?.as_str()? {
        "m" => Some(ScreenAct::Move(place(1)?, place(2)?)),
        "b" => Some(ScreenAct::Button {
            button: *PointerButton::ALL.get(usize::from(number()?))?,
            down: down()?,
        }),
        "s" => Some(ScreenAct::Scroll(far(1)?, far(2)?)),
        "k" => Some(ScreenAct::Key {
            code: number().filter(|code| (1..=LAST_KEY).contains(code))?,
            down: down()?,
        }),
        _ => None,
    }
}

/// What was done, in the order it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acts {
    /// Which [`ControlWord::Allow`] lets them.
    pub grant: u64,
    /// Counts the messages of one grant from 0, so that a missing one is noticed.
    pub number: u64,
    /// Milliseconds since the grant came, by the sender's clock, so that late ones are noticed.
    pub at: u64,
    pub acts: Vec<ScreenAct>,
}

/// One message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlWord {
    /// The sender asks to use the mouse and keyboard of the device it tells.
    Ask,
    /// The sender lets the device it tells, until it says otherwise. The number names this
    /// permission.
    Allow(u64),
    /// The sender's person said no, or their share cannot be controlled.
    Refuse,
    /// It is over: the sender takes its ask, its permission or its hands back.
    End,
    Acts(Acts),
}

impl ControlWord {
    /// The event type of the message.
    #[must_use]
    pub fn event_type() -> String {
        extension_name("call.screen_control")
    }

    /// What the message says, in the call in `room_id`.
    #[must_use]
    pub fn content(&self, room_id: &str) -> Value {
        match self {
            Self::Ask => json!({ "room_id": room_id, "word": "ask" }),
            Self::Allow(grant) => json!({ "room_id": room_id, "word": "allow", "grant": grant }),
            Self::Refuse => json!({ "room_id": room_id, "word": "refuse" }),
            Self::End => json!({ "room_id": room_id, "word": "end" }),
            Self::Acts(done) => {
                let acts: Vec<Value> = done.acts.iter().map(|act| content_of(*act)).collect();
                json!({
                    "room_id": room_id,
                    "word": "acts",
                    "grant": done.grant,
                    "number": done.number,
                    "at": done.at,
                    "acts": acts,
                })
            }
        }
    }

    /// The word `content` holds; `None` when any of it is malformed, so that acts are done all
    /// or not at all.
    #[must_use]
    pub fn read(content: &Value) -> Option<Self> {
        let number = |field| content.get(field)?.as_u64();
        match content.get("word")?.as_str()? {
            "ask" => Some(Self::Ask),
            "allow" => Some(Self::Allow(number("grant")?)),
            "refuse" => Some(Self::Refuse),
            "end" => Some(Self::End),
            "acts" => {
                let acts = content.get("acts")?.as_array()?;
                if acts.len() > MOST_ACTS {
                    return None;
                }
                Some(Self::Acts(Acts {
                    grant: number("grant")?,
                    number: number("number")?,
                    at: number("at")?,
                    acts: acts.iter().map(read_act).collect::<Option<_>>()?,
                }))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(acts: Vec<ScreenAct>) -> ControlWord {
        ControlWord::Acts(Acts {
            grant: 7,
            number: 3,
            at: 1_250,
            acts,
        })
    }

    #[test]
    fn every_word_reads_back_as_it_was_written() {
        let done = PointerButton::ALL
            .into_iter()
            .map(|button| ScreenAct::Button { button, down: true })
            .chain([
                ScreenAct::Move(0, ACROSS),
                ScreenAct::Scroll(-NOTCH, 2 * NOTCH),
                ScreenAct::Key {
                    code: 30,
                    down: true,
                },
                ScreenAct::Key {
                    code: LAST_KEY,
                    down: false,
                },
            ]);
        for word in [
            ControlWord::Ask,
            ControlWord::Allow(7),
            ControlWord::Refuse,
            ControlWord::End,
            acts(Vec::new()),
            acts(done.collect()),
        ] {
            let content = word.content("!call:x");
            assert_eq!(content.get("room_id"), Some(&json!("!call:x")));
            assert_eq!(ControlWord::read(&content), Some(word));
        }
    }

    #[test]
    fn acts_that_make_no_sense_are_refused_with_all_sent_beside_them() {
        let reads = |act: Value| {
            let content = json!({
                "word": "acts", "grant": 1, "number": 0, "at": 0, "acts": [["m", 1, 1], act],
            });
            ControlWord::read(&content).is_some()
        };
        assert!(reads(json!(["k", 30, true])));
        for wrong in [
            json!(["m", 0, 10_001]),
            json!(["m", -1, 0]),
            json!(["m", 0.5, 0]),
            json!(["b", 5, true]),
            json!(["b", 0, 1]),
            json!(["k", 0, true]),
            json!(["k", 248, true]),
            json!(["s", 5_001, 0]),
            json!(["s", 0, -5_001]),
            json!(["x", 1, 1]),
            json!([]),
            json!("m"),
        ] {
            assert!(!reads(wrong.clone()), "{wrong}");
        }
    }

    #[test]
    fn a_word_that_is_too_long_or_lacks_a_part_is_refused() {
        let reads = |word: &ControlWord| ControlWord::read(&word.content("!call:x")).is_some();
        assert!(reads(&acts(vec![ScreenAct::Move(1, 1); MOST_ACTS])));
        assert!(!reads(&acts(vec![ScreenAct::Move(1, 1); MOST_ACTS + 1])));
        assert!(
            reads(&acts(vec![ScreenAct::Scroll(i16::MIN, i16::MAX)])),
            "cut short"
        );
        for wrong in [
            json!({}),
            json!({ "word": "allow" }),
            json!({ "word": "allow", "grant": -1 }),
            json!({ "word": "sing" }),
            json!({ "word": "acts", "grant": 1, "number": 0, "acts": [] }),
            Value::Null,
        ] {
            assert_eq!(ControlWord::read(&wrong), None, "{wrong}");
        }
    }
}
