//! What the speakers just played, kept for the echo canceller (spec 020 T022).
//!
//! The playback thread offers each buffer it hands the speakers, as it is: the output's own
//! rate and channels. It never waits: a buffer that meets the lock taken, or that comes while
//! echo cancellation is off, is dropped. The microphone worker takes what has gathered before
//! each frame, folds it to mono at 48 kHz and feeds the echo canceller.
//!
//! Where the platform can hear all that the computer plays, and the user wants that cancelled
//! too, the whole mix takes the place of Photon's own part of it.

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

/// Told whether everything the computer plays is to be heard.
pub type AllSoundListener = Box<dyn Fn(bool) + Send + Sync>;

/// Everything the computer plays, in place of what Photon does.
#[derive(Default)]
struct AllSound {
    /// The user wants it cancelled as well.
    wanted: AtomicBool,
    /// It comes, so that Photon's own part of it is not to be counted twice.
    heard: AtomicBool,
    listener: Mutex<Option<AllSoundListener>>,
}

/// What was played, waiting for the microphone worker.
#[derive(Default)]
pub struct PlayedReference {
    all: AllSound,
    /// Set while echo cancellation runs; nothing is kept otherwise.
    wanted: AtomicBool,
    waiting: Mutex<Waiting>,
}

impl std::fmt::Debug for PlayedReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayedReference")
            .field("wanted", &self.wanted())
            .field("wants_all", &self.wants_all())
            .finish_non_exhaustive()
    }
}

impl PlayedReference {
    /// Keep what is played from now (`true`), or stop and forget it (`false`).
    pub fn want(&self, wanted: bool) {
        self.all_may_change(|| self.wanted.store(wanted, Ordering::Release));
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

    /// Cancel what other apps play as well from now (`true`), or only what Photon does.
    pub fn want_all(&self, wanted: bool) {
        self.all_may_change(|| self.all.wanted.store(wanted, Ordering::Release));
    }

    fn wants_all(&self) -> bool {
        self.wanted() && self.all.wanted.load(Ordering::Acquire)
    }

    /// Makes `change`, and tells the listener when it changed what is wanted.
    fn all_may_change(&self, change: impl FnOnce()) {
        let listener = self
            .all
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = self.wants_all();
        change();
        let now = self.wants_all();
        if now == before {
            return;
        }
        if !now {
            self.all.heard.store(false, Ordering::Release);
        }
        // Under the lock, so that two changes cannot reach it out of order.
        if let Some(listener) = listener.as_ref() {
            listener(now);
        }
    }

    /// For a call: tell `listener` now, and at each change, whether to hear all that the
    /// computer plays and give it to [`Self::offer_all`]. `None` once the call ended.
    pub fn follow_all(&self, listener: Option<AllSoundListener>) {
        let mut current = self
            .all
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.all.heard.store(false, Ordering::Release);
        if let Some(listener) = &listener
            && self.wants_all()
        {
            listener(true);
        }
        *current = listener;
    }

    /// What the whole computer just played, as for [`Self::offer`], or `None` when that does
    /// not come any more: then what Photon plays counts again.
    pub fn offer_all(&self, played: Option<(&[f32], u32, u16)>) {
        let heard = played.is_some() && self.wants_all();
        self.all.heard.store(heard, Ordering::Release);
        if heard && let Some((samples, rate, channels)) = played {
            self.keep(samples, rate, channels);
        }
    }

    /// What the playback thread just played: `samples`, `channels` interleaved at `rate`.
    /// Never blocks.
    pub fn offer(&self, samples: &[f32], rate: u32, channels: u16) {
        if self.wanted() && !self.all.heard.load(Ordering::Acquire) {
            self.keep(samples, rate, channels);
        }
    }

    fn keep(&self, samples: &[f32], rate: u32, channels: u16) {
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

    /// A reference that counts how often it was told to hear everything, and to stop.
    fn followed() -> (PlayedReference, std::sync::Arc<Mutex<Vec<bool>>>) {
        let reference = PlayedReference::default();
        let told = std::sync::Arc::new(Mutex::new(Vec::new()));
        let tell = std::sync::Arc::clone(&told);
        reference.follow_all(Some(Box::new(move |all| {
            tell.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(all);
        })));
        (reference, told)
    }

    fn taken(reference: &PlayedReference) -> Vec<f32> {
        let mut out = Vec::new();
        reference.take(&mut out);
        out
    }

    #[test]
    fn everything_the_computer_plays_takes_the_place_of_photons_part() {
        let (reference, _) = followed();
        reference.want(true);
        reference.want_all(true);
        reference.offer(&[0.1; 2], 48_000, 2);
        assert_eq!(taken(&reference), [0.1; 2], "nothing else is heard yet");
        reference.offer_all(Some((&[0.5; 2], 48_000, 2)));
        reference.offer(&[0.1; 2], 48_000, 2);
        assert_eq!(taken(&reference), [0.5; 2]);
        reference.offer_all(None);
        reference.offer(&[0.1; 2], 48_000, 2);
        assert_eq!(taken(&reference), [0.1; 2], "it went quiet");
    }

    #[test]
    fn everything_is_heard_only_while_it_and_echo_cancellation_are_wanted() {
        let (reference, told) = followed();
        let told = || told.lock().map(|told| told.clone()).unwrap_or_default();
        reference.want_all(true);
        assert!(told().is_empty(), "echo cancellation is off");
        reference.want(true);
        reference.want(true);
        assert_eq!(told(), [true]);
        reference.offer_all(Some((&[0.5; 2], 48_000, 2)));
        reference.want_all(false);
        assert_eq!(told(), [true, false]);
        reference.offer_all(Some((&[0.5; 2], 48_000, 2)));
        reference.take(&mut Vec::new());
        reference.offer(&[0.1; 2], 48_000, 2);
        assert_eq!(taken(&reference), [0.1; 2], "a late buffer changes nothing");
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
