//! How a remote track's voice packets arrive: which are missing, and how late they are.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use str0m::RtcConfig;
use str0m::format::Codec;
use str0m::media::Mid;

use crate::voice_delay::VoiceDelay;

/// More packets missing in a row than this is a sender that started over, not loss.
const LONGEST_GAP: u64 = 250;

/// How much sound a packet is taken to hold until two in a row have shown it: 20 ms.
const USUAL_STEP: u64 = 960;

/// The most packets that wait behind a missing one: more than come in the longest wait there is
/// ([`VoiceArrivals::hold`]), which is what ends it.
const MOST_WAITING: usize = 64;

/// `config`, set up for voice from a network that loses packets and holds them up: lost ones are
/// asked for again, and the wait for them is short until [`VoiceArrivals`] says another.
#[must_use]
pub fn for_voice(mut config: RtcConfig) -> RtcConfig {
    for payload in config.codec_config().iter_mut() {
        if payload.spec().codec == Codec::Opus {
            payload.set_fb_nack(true);
        }
    }
    config
        .set_reordering_size_audio(MOST_WAITING)
        .set_reordering_timeout_audio(Some(VoiceDelay::default().hold()))
}

/// What a voice packet's arrival says to whoever plays it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arrival {
    /// How many packets with sound in them are missing right before this one.
    pub lost: u8,
    /// How much of this track's sound should wait to be played.
    pub depth: Duration,
    /// Whether the sender was quiet, and sent nothing, right before this one.
    pub after_pause: bool,
}

/// A voice packet as it came.
#[derive(Debug, Clone)]
pub struct VoicePacket {
    pub seq: RangeInclusive<u64>,
    /// When it was spoken, in samples of 48 kHz.
    pub time: u64,
    pub received: Instant,
}

/// The arrivals of every audio track of one connection.
#[derive(Debug, Default)]
pub struct VoiceArrivals {
    tracks: HashMap<Mid, Track>,
    round_trip: Option<Duration>,
}

/// The last packet of one track, and how late they all are.
#[derive(Debug, Clone)]
struct Track {
    seq: u64,
    /// When it was spoken, in samples of 48 kHz.
    time: u64,
    received: Instant,
    /// How much sound a packet holds: the shortest step between two in a row.
    step: u64,
    delay: VoiceDelay,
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

    /// The way to the server and back takes this long, and so does a resend.
    pub const fn set_round_trip(&mut self, round_trip: Duration) {
        self.round_trip = Some(round_trip);
    }

    /// How long a missing packet of `mid` is worth waiting for, once one after it has come.
    #[must_use]
    pub fn hold(&self, mid: Mid) -> Option<Duration> {
        self.tracks.get(&mid).map(|track| track.delay.hold())
    }

    /// Note the next `packet` of `mid`.
    ///
    /// # Errors
    ///
    /// [`OutOfOrder`] when a later one came before it.
    pub fn note(&mut self, mid: Mid, packet: VoicePacket) -> Result<Arrival, OutOfOrder> {
        let VoicePacket {
            seq,
            time,
            received,
        } = packet;
        let (first, newest) = seq.into_inner();
        let track = self.tracks.entry(mid).or_insert_with(|| Track {
            // As if the one before it had come.
            seq: first.wrapping_sub(1),
            time: time.saturating_sub(USUAL_STEP),
            received,
            step: USUAL_STEP,
            delay: VoiceDelay::default(),
        });
        if let Some(round_trip) = self.round_trip {
            track.delay.set_round_trip(round_trip);
        }
        let previous = track.seq;
        let ahead = first.wrapping_sub(previous);
        let passed = time.saturating_sub(track.time);
        let behind = track.received.saturating_duration_since(received);
        track.seq = newest;
        track.time = time;
        track.received = received;
        if first <= previous && ahead != 1 {
            return Err(OutOfOrder { previous });
        }
        if ahead == 1 && passed > 0 {
            track.step = track.step.min(passed);
        }
        let lost = lost(ahead, passed, track.step);
        if ahead == 1 {
            track.delay.came_after_all(behind);
        }
        track.delay.gave_up(lost);
        track.delay.arrived(time, received);
        Ok(Arrival {
            lost,
            depth: track.delay.depth(),
            after_pause: passed > ahead.saturating_mul(track.step),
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
#[allow(clippy::arithmetic_side_effects, clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Packet number `seq`, spoken at `spoken` in packets of 20 ms, and received in step.
    fn packet(start: Instant, seq: u64, spoken: u64) -> VoicePacket {
        VoicePacket {
            seq: seq..=seq,
            time: spoken.saturating_mul(960),
            received: start + Duration::from_millis(spoken.saturating_mul(20)),
        }
    }

    /// Notes packets given as their number and when they were spoken, in packets of 20 ms, and
    /// returns what is missing before each.
    fn missing(packets: &[(u64, u64)]) -> Vec<u8> {
        let mut arrivals = VoiceArrivals::default();
        let mid = Mid::from("a");
        let start = Instant::now();
        let note = |&(seq, spoken): &(u64, u64)| {
            arrivals.note(mid, packet(start, seq, spoken)).unwrap().lost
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
    fn only_what_follows_a_pause_says_so() {
        let mut arrivals = VoiceArrivals::default();
        let start = Instant::now();
        let packets = [(7, 0), (8, 1), (9, 21), (10, 22), (12, 24), (14, 40)];
        let after_pause = packets.map(|(seq, spoken)| {
            let packet = packet(start, seq, spoken);
            arrivals.note(Mid::from("a"), packet).unwrap().after_pause
        });
        assert_eq!(after_pause, [false, false, true, false, false, true]);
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
        let (mid, start) = (Mid::from("a"), Instant::now());
        arrivals.note(mid, packet(start, 8, 0)).unwrap();
        assert_eq!(
            arrivals.note(mid, packet(start, 8, 1)),
            Err(OutOfOrder { previous: 8 })
        );
        arrivals.forget(mid);
        assert_eq!(arrivals.note(mid, packet(start, 3, 0)).unwrap().lost, 0);
        assert_eq!(arrivals.note(mid, packet(start, 4, 1)).unwrap().lost, 0);
    }

    #[test]
    fn a_first_packet_numbered_nought_is_one_like_any_other() {
        assert_eq!(missing(&[(0, 0), (1, 1), (3, 3)]), [0, 0, 1]);
    }

    #[test]
    fn each_track_has_its_own_numbers_and_its_own_wait() {
        let mut arrivals = VoiceArrivals::default();
        let (one, other) = (Mid::from("a"), Mid::from("b"));
        let start = Instant::now();
        for n in 0..500 {
            arrivals.note(one, packet(start, n, n)).unwrap();
            let mut late = packet(start, 900 + n, n);
            late.received += Duration::from_millis(n * 7 % 90);
            assert_eq!(arrivals.note(other, late).unwrap().lost, 0);
        }
        assert_eq!(arrivals.hold(one), Some(Duration::from_millis(10)));
        assert!(arrivals.hold(other) > Some(Duration::from_millis(70)));
        assert_eq!(arrivals.hold(Mid::from("c")), None);
    }

    /// A resend comes after packets that follow it, and is handed over in its place.
    #[test]
    fn resends_that_come_make_it_worth_waiting_and_others_do_not() {
        for resent in [true, false] {
            let mut arrivals = VoiceArrivals::default();
            arrivals.set_round_trip(Duration::from_millis(60));
            let (mid, start) = (Mid::from("a"), Instant::now());
            for n in 0..3_000_u64 {
                let mut next = packet(start, n, n);
                if n % 20 == 7 {
                    let in_time = arrivals.hold(mid) >= Some(Duration::from_millis(75));
                    if !(resent && in_time) {
                        continue;
                    }
                    next.received += Duration::from_millis(95);
                }
                arrivals.note(mid, next).unwrap();
            }
            let waits = arrivals.hold(mid) >= Some(Duration::from_millis(75));
            assert_eq!(waits, resent);
        }
    }
}
