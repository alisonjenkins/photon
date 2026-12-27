//! How messages come into view: a new one rises into place, and those of a room just opened fade
//! in together. The rest of the time nothing moves, and nothing is drawn for it.

use iced::time::Duration;
use iced::time::Instant;

use photon_api::style::motion;

/// How far below its place a message starts, in logical pixels.
const RISE: f32 = 20.0;
const RISES_FOR: Duration = Duration::from_millis(motion::ARRIVAL_MS);
const FADES_FOR: Duration = Duration::from_millis(motion::ROOM_FADE_MS);

/// What came into view last, and when.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Arrival {
    #[default]
    None,
    /// The row with this key, at the end of the list.
    Row(u64, Instant),
    /// The whole list.
    List(Instant),
}

/// How a list is drawn while something in it arrives.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Drawn {
    /// Everything is in its place.
    #[default]
    Still,
    /// The row with this key is so far below its place.
    Lowered(u64, f32),
    /// So much of the list is covered, from 0 to 1.
    Covered(f32),
}

impl Arrival {
    /// How to draw the list at the time `now`.
    #[must_use]
    pub fn at(self, now: Instant) -> Drawn {
        let left = |since: Instant, length: Duration| {
            let gone = now.saturating_duration_since(since).as_secs_f32() / length.as_secs_f32();
            (gone < 1.0).then(|| ease_out_rest(gone))
        };
        match self {
            Self::None => None,
            Self::Row(key, since) => {
                left(since, RISES_FOR).map(|left| Drawn::Lowered(key, RISE * left))
            }
            Self::List(since) => left(since, FADES_FOR).map(Drawn::Covered),
        }
        .unwrap_or_default()
    }
}

/// What is left of a way that is quick to start and gentle to end, `gone` of its time in.
fn ease_out_rest(gone: f32) -> f32 {
    let rest = 1.0 - gone;
    rest * rest * rest
}

/// Whether `now` is `before` with something new at its end, told by what names each row. A
/// message just sent gets another name once the homeserver has it, which is not a new one.
#[must_use]
pub fn grew<'a, T: PartialEq + 'a>(
    mut before: impl DoubleEndedIterator<Item = T>,
    now: impl DoubleEndedIterator<Item = T>,
) -> bool {
    let Some(last) = before.next_back() else {
        return false;
    };
    // Older history is long, and what is new is at the end.
    now.rev()
        .position(|name| name == last)
        .is_some_and(|at| at > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_rises_and_then_is_still() {
        let start = Instant::now();
        let row = Arrival::Row(7, start);
        assert_eq!(row.at(start), Drawn::Lowered(7, RISE));
        let half = row.at(start + RISES_FOR / 2);
        assert!(
            matches!(half, Drawn::Lowered(7, left) if left > 0.0 && left < RISE / 2.0),
            "{half:?}"
        );
        assert_eq!(row.at(start + RISES_FOR), Drawn::Still);
    }

    #[test]
    fn a_list_fades_in_and_then_is_still() {
        let start = Instant::now();
        let list = Arrival::List(start);
        assert_eq!(list.at(start), Drawn::Covered(1.0));
        assert_eq!(list.at(start + FADES_FOR), Drawn::Still);
        assert_eq!(Arrival::None.at(start), Drawn::Still);
    }

    #[test]
    fn only_something_after_the_last_row_is_new() {
        let grew = |before: &[u8], now: &[u8]| grew(before.iter(), now.iter());
        assert!(grew(&[1, 2], &[1, 2, 3]));
        assert!(!grew(&[1, 2], &[1, 2]));
        assert!(!grew(&[2, 3], &[1, 2, 3]), "older history");
        assert!(!grew(&[1, 2], &[1, 9]), "sent, so named anew");
        assert!(!grew(&[], &[1]), "the room just opened");
    }
}
