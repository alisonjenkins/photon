//! What the speakers just played, kept for the echo canceller (spec 020 T022).
//!
//! The playback thread offers each buffer it hands the speakers, as it is: the output's own
//! rate and channels. It never waits: a buffer that meets the lock taken, or that comes while
//! echo cancellation is off, is dropped. The microphone worker takes what has gathered before
//! each frame, folds it to mono at 48 kHz and feeds the echo canceller.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// At most this many samples wait, about a second of stereo at 48 kHz. Older ones go first:
/// the canceller only needs what was played around the moment it hears.
const MOST_WAITING: usize = 96_000;

#[derive(Debug, Default)]
struct Waiting {
    samples: VecDeque<f32>,
    rate: u32,
    channels: u16,
}

/// What was played, waiting for the microphone worker.
#[derive(Debug, Default)]
pub struct PlayedReference {
    /// Set while echo cancellation runs; nothing is kept otherwise.
    wanted: AtomicBool,
    waiting: Mutex<Waiting>,
}

impl PlayedReference {
    /// Keep what is played from now (`true`), or stop and forget it (`false`).
    pub fn want(&self, wanted: bool) {
        self.wanted.store(wanted, Ordering::Release);
        if !wanted {
            self.waiting
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .samples
                .clear();
        }
    }

    /// Whether what is played is kept.
    #[must_use]
    pub fn wanted(&self) -> bool {
        self.wanted.load(Ordering::Acquire)
    }

    /// What the playback thread just played: `samples`, `channels` interleaved at `rate`.
    /// Never blocks.
    pub fn offer(&self, samples: &[f32], rate: u32, channels: u16) {
        if !self.wanted() {
            return;
        }
        let Ok(mut waiting) = self.waiting.try_lock() else {
            return;
        };
        if waiting.rate != rate || waiting.channels != channels {
            waiting.samples.clear();
            waiting.rate = rate;
            waiting.channels = channels;
        }
        waiting.samples.extend(samples.iter().copied());
        let over = waiting.samples.len().saturating_sub(MOST_WAITING);
        if over > 0 {
            let whole = over.next_multiple_of(usize::from(channels.max(1)));
            let len = waiting.samples.len();
            waiting.samples.drain(..whole.min(len));
        }
    }

    /// Move everything waiting into `into`, and say its rate and channels; `None` when
    /// nothing was waiting.
    pub fn take(&self, into: &mut Vec<f32>) -> Option<(u32, u16)> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if waiting.samples.is_empty() {
            return None;
        }
        into.extend(waiting.samples.drain(..));
        Some((waiting.rate, waiting.channels))
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_kept_until_echo_cancellation_wants_it() {
        let reference = PlayedReference::default();
        reference.offer(&[0.5; 4], 48_000, 2);
        let mut out = Vec::new();
        assert_eq!(reference.take(&mut out), None);

        reference.want(true);
        reference.offer(&[0.5; 4], 48_000, 2);
        assert_eq!(reference.take(&mut out), Some((48_000, 2)));
        assert_eq!(out, [0.5; 4]);
        assert_eq!(reference.take(&mut out), None, "taken once");
    }

    #[test]
    fn turning_it_off_forgets_what_waited() {
        let reference = PlayedReference::default();
        reference.want(true);
        reference.offer(&[0.5; 4], 48_000, 1);
        reference.want(false);
        reference.want(true);
        assert_eq!(reference.take(&mut Vec::new()), None);
    }

    #[test]
    fn a_change_of_format_starts_again() {
        let reference = PlayedReference::default();
        reference.want(true);
        reference.offer(&[0.1; 4], 48_000, 2);
        reference.offer(&[0.2; 3], 44_100, 1);
        let mut out = Vec::new();
        assert_eq!(reference.take(&mut out), Some((44_100, 1)));
        assert_eq!(out, [0.2; 3]);
    }

    #[test]
    fn only_the_latest_second_waits_and_whole_frames_go() {
        let reference = PlayedReference::default();
        reference.want(true);
        let first: Vec<f32> = (0..MOST_WAITING).map(|_| 0.1).collect();
        reference.offer(&first, 48_000, 2);
        reference.offer(&[0.9; 4], 48_000, 2);
        let mut out = Vec::new();
        reference.take(&mut out);
        assert_eq!(out.len(), MOST_WAITING);
        assert_eq!(out[out.len() - 4..], [0.9; 4]);
        assert!((out[0] - 0.1).abs() < f32::EPSILON);
    }
}
