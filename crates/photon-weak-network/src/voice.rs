//! What the clients say, and how well it was heard.
//!
//! The voice is a made-up one: a buzzing tone whose pitch and vowels keep changing, so that the
//! codec takes it for speech and no moment sounds like another. It is a function of time alone,
//! so whoever hears a piece of it can tell when it was said. It never pauses, so every silence
//! that is heard was made by the call.

use std::f64::consts::TAU;
use std::time::Duration;

pub const RATE: u32 = 48_000;

/// The rate the heard sound is compared at.
const COMPARED_RATE: u32 = 8_000;
const STEP: usize = (RATE / COMPARED_RATE) as usize;
/// A piece this long is silent when nothing in it is louder than `QUIET`.
const PIECE: usize = RATE as usize / 100;
const QUIET: f32 = 0.01;
/// How much sound is compared at once, and how often.
const COMPARED: Duration = Duration::from_millis(100);
const COMPARED_EVERY: Duration = Duration::from_millis(250);
/// The longest delay looked for.
const LONGEST_DELAY: Duration = Duration::from_secs(3);
/// Sound that is less like what was said than this is not clear.
const CLEAR: f32 = 0.6;

/// Somebody's voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speaker {
    /// The middle of its pitch, in Hz.
    pub pitch: f64,
}

impl Speaker {
    /// The sound at `at` seconds.
    pub fn sample(self, at: f64) -> f32 {
        // The pitch wanders by a fifth either way; the phase is its integral.
        const WANDER: [(f64, f64); 3] = [(0.10, 0.83), (0.07, 0.31), (0.04, 2.17)];
        // The first two resonances of five vowels, in Hz.
        const VOWELS: [(f64, f64); 5] = [
            (730.0, 1090.0),
            (270.0, 2290.0),
            (570.0, 840.0),
            (530.0, 1840.0),
            (300.0, 870.0),
        ];
        let mut pitch = 1.0;
        let mut turns = at;
        for (depth, hz) in WANDER {
            pitch += depth * (TAU * hz * at).sin();
            turns -= depth * (TAU * hz * at).cos() / (TAU * hz);
        }
        let (pitch, phase) = (pitch * self.pitch, (turns * self.pitch).fract() * TAU);
        let place = (at * 4.3).rem_euclid(5.0);
        let (from, blend) = (place as usize, place.fract());
        let (a, b) = (VOWELS[from % 5], VOWELS[(from + 2) % 5]);
        let formants = [
            a.0 + (b.0 - a.0) * blend,
            a.1 + (b.1 - a.1) * blend,
            2_700.0,
        ];
        let mut sound = 0.0;
        for harmonic in 1..=40_u32 {
            let harmonic = f64::from(harmonic);
            let hz = pitch * harmonic;
            if hz > 3_500.0 {
                break;
            }
            let loud: f64 = formants
                .iter()
                .zip([1.0, 0.6, 0.25])
                .map(|(formant, share)| share / (1.0 + ((hz - formant) / 120.0).powi(2)))
                .sum();
            sound += (loud + 0.05) * (phase * harmonic).sin();
        }
        (sound * 0.12) as f32
    }
}

/// How a voice was heard for a while.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Hearing {
    /// The share of the time nothing was heard, in percent.
    pub silent_percent: f64,
    pub longest_silence_ms: u64,
    /// The share of what was heard that was not like what was said, in percent.
    pub unclear_percent: f64,
    /// From the microphone to the loudspeaker.
    pub delay_ms: Option<u64>,
    /// The delay that one in twenty moments is over.
    pub worst_delay_ms: Option<u64>,
}

/// Mono sound at [`RATE`] as it was played. Silence where nothing was.
#[derive(Debug, Default, Clone)]
pub struct Tape {
    samples: Vec<f32>,
}

impl Tape {
    /// Adds sound that began to play at `at` to whatever plays then.
    pub fn add(&mut self, at: Duration, mono: impl ExactSizeIterator<Item = f32>) {
        let from = index(at);
        let to = from + mono.len();
        if self.samples.len() < to {
            self.samples.resize(to, 0.0);
        }
        for (slot, sample) in self.samples[from..to].iter_mut().zip(mono) {
            *slot += sample;
        }
    }

    /// Adds what is on `other`.
    pub fn join(&mut self, other: Self) {
        self.add(Duration::ZERO, other.samples.into_iter());
    }

    fn between(&self, from: Duration, to: Duration) -> Vec<f32> {
        let (from, to) = (index(from), index(to));
        (from..to)
            .map(|at| self.samples.get(at).copied().unwrap_or(0.0))
            .collect()
    }

    /// The moments from `from` to `to` nothing was heard, each with how long it lasted.
    pub fn silences(&self, from: Duration, to: Duration) -> Vec<(Duration, Duration)> {
        const LONG: Duration = Duration::from_millis(10);
        let mut silences: Vec<(Duration, Duration)> = Vec::new();
        let mut at = from;
        for piece in self.between(from, to).chunks(PIECE) {
            if piece.iter().all(|sample| sample.abs() < QUIET) {
                match silences.last_mut() {
                    Some((began, lasted)) if *began + *lasted == at => *lasted += LONG,
                    _ => silences.push((at, LONG)),
                }
            }
            at += LONG;
        }
        silences
    }

    /// When sound is first heard at or after `from` that goes on for `for_long` with hardly a
    /// gap.
    pub fn heard_again(
        &self,
        from: Duration,
        to: Duration,
        for_long: Duration,
    ) -> Option<Duration> {
        let loud: Vec<bool> = self
            .between(from, to)
            .chunks(PIECE)
            .map(|piece| piece.iter().any(|sample| sample.abs() >= QUIET))
            .collect();
        let window = (for_long.as_millis() / 10) as usize;
        let first = loud.windows(window).position(|ahead| {
            ahead[0] && ahead.iter().filter(|loud| **loud).count() * 5 >= window * 4
        })?;
        Some(from + Duration::from_millis(first as u64 * 10))
    }

    /// When sound is back for good after the last silence as long as `for_long`; `from` if there
    /// was none.
    pub fn back_after(&self, from: Duration, to: Duration, for_long: Duration) -> Option<Duration> {
        let last = self
            .silences(from, to)
            .into_iter()
            .rfind(|(_, lasted)| *lasted >= for_long)
            .map_or(from, |(began, lasted)| began + lasted);
        self.heard_again(last, to, for_long)
    }

    /// How `speaker` was heard from `from` to `to`. Both count from when `speaker` was at 0.
    pub fn hearing(&self, speaker: Speaker, from: Duration, to: Duration) -> Hearing {
        let silences = self.silences(from, to);
        let silent: Duration = silences.iter().map(|(_, lasted)| *lasted).sum();
        let mut hearing = Hearing {
            silent_percent: percent(silent.as_secs_f64(), (to - from).as_secs_f64()),
            longest_silence_ms: silences
                .iter()
                .map(|(_, lasted)| lasted.as_millis() as u64)
                .max()
                .unwrap_or(0),
            ..Hearing::default()
        };
        let said_from = from.saturating_sub(LONGEST_DELAY);
        let said: Vec<f32> = (0..((to - said_from).as_secs_f64() * f64::from(COMPARED_RATE))
            as usize)
            .map(|n| speaker.sample(said_from.as_secs_f64() + n as f64 / f64::from(COMPARED_RATE)))
            .collect();
        let (mut delays, mut compared, mut unclear) = (Vec::new(), 0_u32, 0_u32);
        let mut at = from;
        while at + COMPARED <= to {
            let whole = self.silences(at, at + COMPARED).is_empty();
            if whole {
                let heard: Vec<f32> = self
                    .between(at, at + COMPARED)
                    .as_chunks::<STEP>()
                    .0
                    .iter()
                    .map(|few| few.iter().sum::<f32>() / STEP as f32)
                    .collect();
                let end = ((at - said_from).as_secs_f64() * f64::from(COMPARED_RATE)) as usize;
                compared += 1;
                match delay_of(&heard, &said, end) {
                    Some(delay) => delays.push(delay),
                    None => unclear += 1,
                }
            }
            at += COMPARED_EVERY;
        }
        delays.sort_unstable();
        hearing.unclear_percent = percent(f64::from(unclear), f64::from(compared));
        hearing.delay_ms = share_of(&delays, 0.5);
        hearing.worst_delay_ms = share_of(&delays, 0.95);
        hearing
    }
}

/// The value that `share` of `sorted` is not over.
pub fn share_of<T: Copy>(sorted: &[T], share: f64) -> Option<T> {
    let last = sorted.len().checked_sub(1)?;
    sorted.get((last as f64 * share).round() as usize).copied()
}

fn percent(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        part / whole * 100.0
    } else {
        0.0
    }
}

fn index(at: Duration) -> usize {
    (at.as_secs_f64() * f64::from(RATE)).round() as usize
}

/// How many milliseconds before `end` what was `heard` begins in `said`, if it is clear.
fn delay_of(heard: &[f32], said: &[f32], end: usize) -> Option<u64> {
    let longest = (LONGEST_DELAY.as_secs() as usize) * COMPARED_RATE as usize;
    let energy = |sound: &[f32]| sound.iter().map(|sample| sample * sample).sum::<f32>();
    let own = energy(heard);
    let (mut best, mut best_at) = (CLEAR, None);
    for delay in 0..=longest.min(end) {
        let Some(piece) = said.get(end - delay..end - delay + heard.len()) else {
            continue;
        };
        let alike: f32 = heard.iter().zip(piece).map(|(a, b)| a * b).sum();
        let alike = alike / (own * energy(piece)).sqrt().max(f32::MIN_POSITIVE);
        if alike > best {
            (best, best_at) = (alike, Some(delay));
        }
    }
    best_at.map(|delay| delay as u64 * 1000 / u64::from(COMPARED_RATE))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: Speaker = Speaker { pitch: 140.0 };
    const BOB: Speaker = Speaker { pitch: 210.0 };

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// `speaker` as heard `delay` late for four seconds, with `lost` of every ten 20 ms frames
    /// missing.
    fn tape(speaker: Speaker, delay: Duration, lost: usize) -> Tape {
        let mut tape = Tape::default();
        for frame in (0..200_usize).filter(|frame| frame % 10 >= lost) {
            let said = ms(frame as u64 * 20);
            let sound = (0..960_u32)
                .map(move |n| speaker.sample(said.as_secs_f64() + f64::from(n) / f64::from(RATE)));
            tape.add(said + delay, sound);
        }
        tape
    }

    #[test]
    fn the_voice_is_never_silent_nor_clipped() {
        for speaker in [ALICE, BOB] {
            let whole: Vec<f32> = (0..RATE * 4)
                .map(|n| speaker.sample(f64::from(n) / f64::from(RATE)))
                .collect();
            assert!(whole.iter().all(|sample| sample.abs() < 0.9));
            for piece in whole.chunks(PIECE) {
                assert!(piece.iter().any(|sample| sample.abs() > QUIET * 2.0));
            }
        }
    }

    #[test]
    fn a_whole_voice_is_heard_with_its_delay() {
        let hearing = tape(ALICE, ms(137), 0).hearing(ALICE, ms(1000), ms(3500));
        assert!(hearing.silent_percent < 0.1, "{hearing:?}");
        assert!(hearing.unclear_percent < 0.1, "{hearing:?}");
        assert!(
            hearing
                .delay_ms
                .is_some_and(|delay| delay.abs_diff(137) <= 1),
            "{hearing:?}"
        );
    }

    #[test]
    fn missing_frames_are_silence() {
        let hearing = tape(ALICE, ms(100), 2).hearing(ALICE, ms(1000), ms(3000));
        assert!((hearing.silent_percent - 20.0).abs() < 1.5, "{hearing:?}");
        assert_eq!(hearing.longest_silence_ms, 40);
    }

    #[test]
    fn another_voice_is_not_clear() {
        let hearing = tape(BOB, ms(100), 0).hearing(ALICE, ms(1000), ms(3000));
        assert!(hearing.unclear_percent > 90.0, "{hearing:?}");
    }

    #[test]
    fn a_voice_that_comes_back_is_noticed() {
        let mut tape = tape(ALICE, ms(1500), 0);
        assert_eq!(tape.heard_again(ms(0), ms(3000), ms(500)), Some(ms(1500)));
        assert_eq!(tape.back_after(ms(0), ms(3000), ms(500)), Some(ms(1500)));
        // Nothing is back while it lasts.
        assert_eq!(tape.back_after(ms(0), ms(1400), ms(500)), None);
        // A click before it does not count.
        tape.add(ms(200), vec![0.5; 480].into_iter());
        assert_eq!(tape.heard_again(ms(0), ms(3000), ms(500)), Some(ms(1500)));
    }
}
