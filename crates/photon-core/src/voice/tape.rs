//! The running call's sound, both ways, for a recording (spec 021 B8).
//!
//! The playback thread offers what the speakers play and the microphone worker what it sends.
//! Neither is kept unless a recording runs, and the playback thread never waits: a buffer
//! that meets the lock taken is dropped. The recorder asks for the next samples by its own
//! clock. The devices run by theirs, so each side is read a little behind to ride out their
//! unevenness, and falls silent when it runs dry.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use photon_platform::recording::{RECORDING_RATE, RecordingSource};

/// A side starts to play once a fifth of a second waits: 1 / this of its rate.
const LAG_DIVISOR: u32 = 5;
/// A side that has this many seconds waiting is cut back to the lag.
const MOST_SECONDS: usize = 1;

type Frame = [f32; 2];

/// One side of the call: a queue of stereo frames at its own rate.
#[derive(Debug, Default)]
struct Side {
    frames: VecDeque<Frame>,
    rate: u32,
    /// Set once enough waits, until the queue runs dry.
    playing: bool,
    /// How far the reader is between the first two frames, in 1 / [`RECORDING_RATE`].
    phase: u32,
}

impl Side {
    fn push(&mut self, samples: &[f32], rate: u32, channels: u16) {
        if self.rate != rate {
            *self = Self {
                rate,
                ..Self::default()
            };
        }
        let channels = usize::from(channels.max(1));
        self.frames
            .extend(samples.chunks_exact(channels).map(|frame| {
                let left = frame.first().copied().unwrap_or_default();
                // Of a surround output only the front pair is kept.
                [left, frame.get(1).copied().unwrap_or(left)]
            }));
        let most = seconds(rate).saturating_mul(MOST_SECONDS);
        if self.frames.len() > most {
            let over = self.frames.len().saturating_sub(lag(rate));
            self.frames.drain(..over);
        }
    }

    fn next(&mut self) -> Frame {
        if !self.playing {
            self.playing = self.rate > 0 && self.frames.len() >= lag(self.rate);
        }
        if !self.playing {
            return Frame::default();
        }
        let Some(&here) = self.frames.front() else {
            self.playing = false;
            self.phase = 0;
            return Frame::default();
        };
        let after = self.frames.get(1).copied().unwrap_or(here);
        let part = between(self.phase);
        self.phase = self.phase.saturating_add(self.rate);
        while self.phase >= RECORDING_RATE {
            self.phase = self.phase.saturating_sub(RECORDING_RATE);
            self.frames.pop_front();
        }
        let mix = |a: f32, b: f32| (b - a).mul_add(part, a);
        let ([left, right], [next_left, next_right]) = (here, after);
        [mix(left, next_left), mix(right, next_right)]
    }
}

fn seconds(rate: u32) -> usize {
    usize::try_from(rate).unwrap_or(usize::MAX)
}

fn lag(rate: u32) -> usize {
    seconds(rate.checked_div(LAG_DIVISOR).unwrap_or_default())
}

#[allow(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "both are far below f32's exact range"
)]
fn between(phase: u32) -> f32 {
    phase as f32 / RECORDING_RATE as f32
}

fn lock(side: &Mutex<Side>) -> MutexGuard<'_, Side> {
    side.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What both sides of the call sound like, while a recording wants it.
#[derive(Debug, Default)]
pub struct CallTape {
    wanted: AtomicBool,
    heard: Mutex<Side>,
    said: Mutex<Side>,
}

impl CallTape {
    /// Keep the call's sound from now (`true`), or stop and forget it (`false`).
    pub fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::Release);
        *lock(&self.heard) = Side::default();
        *lock(&self.said) = Side::default();
    }

    /// What the playback thread just played: `samples`, `channels` interleaved at `rate`.
    /// Never blocks.
    pub fn offer_heard(&self, samples: &[f32], rate: u32, channels: u16) {
        if self.wanted.load(Ordering::Acquire)
            && let Ok(mut heard) = self.heard.try_lock()
        {
            heard.push(samples, rate, channels);
        }
    }

    /// What the microphone just sent, in the same form.
    pub fn offer_said(&self, samples: &[f32], rate: u32, channels: u16) {
        if self.wanted.load(Ordering::Acquire) {
            lock(&self.said).push(samples, rate, channels);
        }
    }
}

impl RecordingSource for CallTape {
    fn next(&self, stereo: &mut [f32]) {
        for (index, side) in [&self.heard, &self.said].into_iter().enumerate() {
            let mut side = lock(side);
            for frame in stereo.as_chunks_mut::<2>().0 {
                for (sample, new) in frame.iter_mut().zip(side.next()) {
                    let so_far = if index == 0 { 0.0 } else { *sample };
                    *sample = (so_far + new).clamp(-1.0, 1.0);
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "the values are exact, and a test that panics is a failing test"
)]
mod tests {
    use super::*;

    fn next(tape: &CallTape, frames: usize) -> Vec<f32> {
        let mut out = vec![9.0; frames.saturating_mul(2)];
        tape.next(&mut out);
        out
    }

    #[test]
    fn both_sides_are_heard_together_once_enough_waits() {
        let tape = CallTape::default();
        tape.want(true);
        tape.offer_heard(&vec![0.25; 9_600 * 2], 48_000, 2);
        assert_eq!(next(&tape, 4), [0.25; 8]);
        tape.offer_said(&vec![0.5; 9_599], 48_000, 1);
        assert_eq!(next(&tape, 4), [0.25; 8], "a side that is too short waits");
        tape.offer_said(&[0.5; 1], 48_000, 1);
        assert_eq!(next(&tape, 4), [0.75; 8]);
    }

    #[test]
    fn a_side_that_runs_dry_is_silent_until_enough_waits_again() {
        let tape = CallTape::default();
        tape.want(true);
        tape.offer_said(&vec![0.5; 9_600], 48_000, 1);
        let out = next(&tape, 9_601);
        assert_eq!(out[9_599 * 2], 0.5);
        assert_eq!(out[9_600 * 2], 0.0);
        tape.offer_said(&[0.5; 100], 48_000, 1);
        assert_eq!(next(&tape, 1), [0.0; 2]);
    }

    #[test]
    fn another_rate_is_read_at_its_own_speed() {
        let tape = CallTape::default();
        tape.want(true);
        let rising: Vec<f32> = [0.0, 0.5].repeat(4_800);
        tape.offer_said(&rising, 24_000, 1);
        let out = next(&tape, 4);
        assert_eq!(out, [0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.25, 0.25]);
        assert!(next(&tape, 19_196).iter().any(|sample| *sample > 0.0));
        assert_eq!(next(&tape, 2), [0.0; 4], "9,600 frames last 19,200");
    }

    #[test]
    fn a_reader_that_falls_behind_goes_on_with_the_latest() {
        let tape = CallTape::default();
        tape.want(true);
        tape.offer_said(&vec![0.1; 48_000], 48_000, 1);
        tape.offer_said(&vec![0.9; 9_600], 48_000, 1);
        assert_eq!(next(&tape, 1), [0.9; 2]);
    }

    #[test]
    fn nothing_is_kept_unless_a_recording_runs() {
        let tape = CallTape::default();
        tape.offer_said(&vec![0.5; 9_600], 48_000, 1);
        assert_eq!(next(&tape, 1), [0.0; 2]);
        tape.want(true);
        tape.offer_heard(&vec![0.5; 9_600], 48_000, 1);
        tape.want(false);
        tape.want(true);
        assert_eq!(next(&tape, 1), [0.0; 2]);
    }

    #[test]
    fn loud_sides_together_stay_in_range() {
        let tape = CallTape::default();
        tape.want(true);
        tape.offer_heard(&vec![0.8; 9_600], 48_000, 1);
        tape.offer_said(&vec![0.8; 9_600], 48_000, 1);
        assert_eq!(next(&tape, 1), [1.0; 2]);
    }
}
