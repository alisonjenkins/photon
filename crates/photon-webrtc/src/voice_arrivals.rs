//! How a remote track's voice packets arrive: which are missing.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use str0m::media::Mid;

/// More packets missing in a row than this is a sender that started over, not loss.
const LONGEST_GAP: u64 = 250;

/// How much sound a packet is taken to hold until two in a row have shown it: 20 ms.
const USUAL_STEP: u64 = 960;

/// What a voice packet's arrival says to whoever plays it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arrival {
    /// How many packets with sound in them are missing right before this one.
    pub lost: u8,
}

/// The arrivals of every audio track of one connection.
#[derive(Debug, Default)]
pub struct VoiceArrivals {
    tracks: HashMap<Mid, Track>,
}

/// The last packet of one track.
#[derive(Debug, Clone, Copy)]
struct Track {
    seq: u64,
    /// When it was spoken, in samples of 48 kHz.
    time: u64,
    /// How much sound a packet holds: the shortest step between two in a row.
    step: u64,
}

/// A packet that is older than the one handed over before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfOrder {
    pub previous: u64,
}

impl VoiceArrivals {
    /// Forget `mid`, which now carries another sender.
    ///
    /// A sender starts its sequence numbers where it likes, usually far from where the
    /// previous sender on the mid stopped, and that is neither loss nor disorder.
    pub fn forget(&mut self, mid: Mid) {
        self.tracks.remove(&mid);
    }

    /// Note the next packet of `mid`, which has the numbers `seq` and was spoken at `time`.
    ///
    /// # Errors
    ///
    /// [`OutOfOrder`] when a later one came before it.
    pub fn note(
        &mut self,
        mid: Mid,
        seq: RangeInclusive<u64>,
        time: u64,
    ) -> Result<Arrival, OutOfOrder> {
        let (first, last) = seq.into_inner();
        let track = Track {
            seq: last,
            time,
            step: USUAL_STEP,
        };
        let Some(before) = self.tracks.insert(mid, track) else {
            return Ok(Arrival::default());
        };
        let ahead = first.saturating_sub(before.seq);
        if ahead == 0 {
            return Err(OutOfOrder {
                previous: before.seq,
            });
        }
        let passed = time.saturating_sub(before.time);
        let step = if ahead == 1 && passed > 0 {
            before.step.min(passed)
        } else {
            before.step
        };
        if let Some(track) = self.tracks.get_mut(&mid) {
            track.step = step;
        }
        Ok(Arrival {
            lost: lost(ahead, passed, step),
        })
    }
}

/// How many packets of sound are missing where the numbers went `ahead` and the sound `passed`
/// samples on, and a packet holds `step`.
///
/// Both have to say so. A number without sound is padding, and sound without a number is a
/// pause the sender chose not to send. Filling in for either would be wrong, and would spoil
/// the decoding of what comes next.
fn lost(ahead: u64, passed: u64, step: u64) -> u8 {
    if ahead > LONGEST_GAP {
        return 0;
    }
    let steps = passed.checked_div(step).unwrap_or(0);
    let missing = ahead.min(steps).saturating_sub(1);
    u8::try_from(missing).unwrap_or(u8::MAX)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Notes packets given as their number and when they were spoken, in packets of 20 ms, and
    /// returns what is missing before each.
    fn missing(packets: &[(u64, u64)]) -> Vec<u8> {
        let mut arrivals = VoiceArrivals::default();
        let mid = Mid::from("a");
        let note = |&(seq, spoken): &(u64, u64)| {
            let time = spoken.saturating_mul(960);
            arrivals.note(mid, seq..=seq, time).unwrap().lost
        };
        packets.iter().map(note).collect()
    }

    #[test]
    fn nothing_is_missing_from_packets_in_a_row() {
        assert_eq!(missing(&[(7, 0), (8, 1), (9, 2)]), [0, 0, 0]);
    }

    #[test]
    fn packets_lost_are_counted() {
        assert_eq!(missing(&[(7, 0), (8, 1), (10, 3), (14, 7)]), [0, 0, 1, 3]);
        assert_eq!(missing(&[(7, 0), (9, 2)]), [0, 1], "before a step is known");
    }

    #[test]
    fn a_pause_that_was_not_sent_is_not_loss() {
        assert_eq!(missing(&[(7, 0), (8, 1), (9, 21)]), [0, 0, 0]);
    }

    #[test]
    fn what_is_lost_around_a_pause_is_only_what_had_a_number() {
        assert_eq!(missing(&[(7, 0), (8, 1), (10, 21)]), [0, 0, 1]);
    }

    #[test]
    fn a_number_without_sound_is_not_loss() {
        assert_eq!(missing(&[(7, 0), (8, 1), (10, 2), (11, 3)]), [0, 0, 0, 0]);
    }

    #[test]
    fn a_sender_that_starts_over_lost_nothing() {
        assert_eq!(missing(&[(7, 0), (8, 1), (5000, 6000), (5001, 6001)]), [0; 4]);
        assert_eq!(missing(&[(7, 0), (8, 1), (258, 251)]), [0, 0, 249], "the longest gap");
    }

    #[test]
    fn time_that_goes_back_is_not_loss() {
        assert_eq!(missing(&[(7, 50), (8, 51), (10, 3), (11, 4)]), [0, 0, 0, 0]);
    }

    #[test]
    fn an_older_packet_is_told_apart_and_a_new_sender_is_not_one() {
        let mut arrivals = VoiceArrivals::default();
        let mid = Mid::from("a");
        arrivals.note(mid, 7..=8, 0).unwrap();
        assert_eq!(
            arrivals.note(mid, 8..=8, 960),
            Err(OutOfOrder { previous: 8 })
        );
        arrivals.forget(mid);
        assert_eq!(arrivals.note(mid, 3..=3, 0), Ok(Arrival::default()));
    }

    #[test]
    fn each_track_has_its_own_numbers() {
        let mut arrivals = VoiceArrivals::default();
        let (one, other) = (Mid::from("a"), Mid::from("b"));
        arrivals.note(one, 7..=7, 0).unwrap();
        arrivals.note(other, 90..=90, 0).unwrap();
        assert_eq!(arrivals.note(one, 8..=8, 960).unwrap().lost, 0);
        assert_eq!(arrivals.note(other, 92..=92, 1920).unwrap().lost, 1);
    }
}
