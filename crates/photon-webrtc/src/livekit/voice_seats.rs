//! Which microphones are decoded when many send at once.
//!
//! Nobody can follow more than a few voices together, and each one costs a decoder, so only
//! [`SEATS`] are decoded at a time. While fewer than that send, everybody has a seat and none of
//! this shows. Once they are taken, a voice gets the seat of somebody who stopped sending or
//! has been quiet. Who speaks is known from the SFU, which hears the level of every microphone,
//! so an open microphone in a silent room does not keep a speaker out.

use std::collections::HashMap;
use std::time::Duration;
use std::time::Instant;

/// How many microphones are decoded at once.
pub const SEATS: usize = 12;
/// A microphone that sent nothing for this long has left its seat. One packet is 20 ms.
const GONE: Duration = Duration::from_millis(500);
/// How long somebody is quiet before a speaker gets their seat: longer than the gap between two
/// words.
const QUIET: Duration = Duration::from_millis(600);
/// And before somebody gets it of whom it is not known that they speak. Long, as with many open
/// microphones the seats would go around all the time.
const LONG_QUIET: Duration = Duration::from_secs(5);
/// The level from which a frame counts as somebody speaking: -50 dB of full scale.
const LOUD: f32 = 0.003;

#[derive(Debug, Clone, Copy)]
struct Seat {
    sent: Instant,
    /// When they were last loud, or sat down.
    loud: Instant,
}

/// The microphones that are decoded, by `mid`.
#[derive(Debug, Default)]
pub struct VoiceSeats(HashMap<String, Seat>);

/// Whether a microphone is decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seated {
    Yes,
    /// Yes, and this one is not any more.
    InPlaceOf(String),
    No,
}

impl VoiceSeats {
    /// `mid` sent a packet at `now`; `speaks` is what the SFU says of its person.
    pub fn sent(&mut self, mid: &str, speaks: bool, now: Instant) -> Seated {
        if let Some(seat) = self.0.get_mut(mid) {
            seat.sent = now;
            return Seated::Yes;
        }
        let given_up = if self.0.len() < SEATS {
            None
        } else {
            let Some(other) = self.free(speaks, now) else {
                return Seated::No;
            };
            self.0.remove(&other);
            Some(other)
        };
        let seat = Seat {
            sent: now,
            loud: now,
        };
        self.0.insert(mid.to_owned(), seat);
        given_up.map_or(Seated::Yes, Seated::InPlaceOf)
    }

    /// Whose seat somebody may have who `speaks`, or may not.
    fn free(&self, speaks: bool, now: Instant) -> Option<String> {
        let quiet = if speaks { QUIET } else { LONG_QUIET };
        let since = |then: Instant| now.saturating_duration_since(then);
        self.0
            .iter()
            .filter(|(_, seat)| since(seat.sent) >= GONE || since(seat.loud) >= quiet)
            .min_by_key(|(_, seat)| seat.loud)
            .map(|(mid, _)| mid.clone())
    }

    /// What `mid` sent was decoded to `samples`, of which `heard` says whether they are played.
    pub fn decoded(&mut self, mid: &str, samples: &[f32], heard: bool, now: Instant) {
        if let Some(seat) = self.0.get_mut(mid)
            && heard
            && is_loud(samples)
        {
            seat.loud = now;
        }
    }

    /// `mid` is somebody else's from now on.
    pub fn forget(&mut self, mid: &str) {
        self.0.remove(mid);
    }
}

fn is_loud(samples: &[f32]) -> bool {
    let count = f32::from(u16::try_from(samples.len()).unwrap_or(u16::MAX));
    let sum: f32 = samples.iter().map(|sample| sample * sample).sum();
    sum > LOUD * LOUD * count
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "tests add small fixed times"
)]
mod tests {
    use super::*;

    const WORD: [f32; 4] = [0.1, -0.1, 0.1, -0.1];
    const NOISE: [f32; 4] = [0.001, -0.001, 0.001, -0.001];

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn full(now: Instant) -> VoiceSeats {
        let mut seats = VoiceSeats::default();
        for n in 0..SEATS {
            assert_eq!(seats.sent(&n.to_string(), false, now), Seated::Yes);
        }
        seats
    }

    /// Everybody seated sends a frame of `samples`.
    fn all_send(seats: &mut VoiceSeats, samples: &[f32], now: Instant) {
        for n in 0..SEATS {
            let mid = n.to_string();
            assert_eq!(seats.sent(&mid, false, now), Seated::Yes);
            seats.decoded(&mid, samples, true, now);
        }
    }

    #[test]
    fn while_everybody_talks_nobody_loses_their_seat() {
        let start = Instant::now();
        let mut seats = full(start);
        for tick in 0..400 {
            let now = start + ms(tick * 20);
            all_send(&mut seats, &WORD, now);
            assert_eq!(seats.sent("late", true, now), Seated::No);
        }
    }

    #[test]
    fn a_speaker_gets_the_seat_of_who_was_quiet_longest() {
        let start = Instant::now();
        let mut seats = full(start);
        all_send(&mut seats, &WORD, start + ms(100));
        let now = start + ms(599);
        all_send(&mut seats, &NOISE, now);
        seats.decoded("3", &WORD, false, now);
        for other in (0..SEATS).filter(|n| *n != 3) {
            seats.decoded(&other.to_string(), &WORD, true, now);
        }
        assert_eq!(seats.sent("late", true, start + ms(699)), Seated::No);
        let now = start + ms(700);
        assert_eq!(
            seats.sent("other", false, now),
            Seated::No,
            "not known to speak"
        );
        assert_eq!(
            seats.sent("late", true, now),
            Seated::InPlaceOf("3".to_owned())
        );
        assert_eq!(seats.sent("late", false, now), Seated::Yes);
        assert_eq!(seats.sent("3", true, now), Seated::No);
    }

    #[test]
    fn who_is_not_known_to_speak_waits_longer() {
        let start = Instant::now();
        let mut seats = full(start);
        all_send(&mut seats, &NOISE, start + ms(4_999));
        assert_eq!(seats.sent("late", false, start + ms(4_999)), Seated::No);
        let taken = seats.sent("late", false, start + ms(5_000));
        assert!(matches!(taken, Seated::InPlaceOf(_)), "{taken:?}");
    }

    #[test]
    fn who_stopped_sending_or_left_makes_room() {
        let start = Instant::now();
        let mut seats = full(start);
        let now = start + ms(499);
        assert_eq!(seats.sent("late", false, now), Seated::No);
        for n in 1..SEATS {
            seats.sent(&n.to_string(), false, now);
        }
        let taken = seats.sent("late", false, start + ms(500));
        assert_eq!(taken, Seated::InPlaceOf("0".to_owned()));
        seats.forget("1");
        assert_eq!(seats.sent("0", false, now), Seated::Yes);
    }

    #[test]
    fn a_whisper_is_loud_and_a_quiet_room_is_not() {
        assert!(is_loud(&[0.004; 1920]));
        assert!(!is_loud(&[0.002; 1920]));
        assert!(!is_loud(&[]));
    }
}
