//! What the join hint says about the open room's call.
//!
//! Who is in that call is the core's reading, `CallVm::presence` (spec 017, T024): the core
//! watches the call of the room it opens, and `CallVm::people_in` gives the count for a room.

/// What the join hint says for a room with `people` in its call, naming the chord `keys` that
/// joins; with no chord bound it says only whether a call is going.
#[must_use]
pub fn hint_text(people: usize, keys: Option<&str>) -> String {
    let going = match people {
        0 => None,
        1 => Some("Call in progress \u{b7} 1 person".to_owned()),
        n => Some(format!("Call in progress \u{b7} {n} people")),
    };
    match (going, keys) {
        (None, Some(keys)) => format!("{keys} to start a call"),
        (None, None) => "No call yet".to_owned(),
        (Some(going), Some(keys)) => format!("{going} \u{2014} {keys} to join"),
        (Some(going), None) => going,
    }
}
