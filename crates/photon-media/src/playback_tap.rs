//! A copy of what the speakers play, for echo cancellation (spec 020 T022).
//!
//! The output callback hands each mixed buffer to the tap set here, as it is: the stream's
//! own rate and interleaved channels. The callback runs on the audio thread, so it never
//! waits for the tap: while the tap is being set it is skipped for that buffer.

use std::sync::{Arc, Mutex, PoisonError};

/// Takes what was just played: samples, sample rate, channels. It runs on the audio thread
/// and must not block.
pub type PlaybackTap = Arc<dyn Fn(&[f32], u32, u16) + Send + Sync>;

static TAP: Mutex<Option<PlaybackTap>> = Mutex::new(None);

/// Hand what is played to `tap` from the next buffer on, or to nothing with `None`.
pub fn set(tap: Option<PlaybackTap>) {
    *TAP.lock().unwrap_or_else(PoisonError::into_inner) = tap;
}

/// What the output callback just played. Skipped, not waited for, while the tap is being set.
pub fn offer(samples: &[f32], rate: u32, channels: u16) {
    let Ok(tap) = TAP.try_lock() else {
        return;
    };
    if let Some(tap) = tap.as_ref() {
        tap(samples, rate, channels);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn what_is_played_reaches_the_tap_until_it_is_taken_away() {
        let heard = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&heard);
        set(Some(Arc::new(move |samples, rate, channels| {
            assert_eq!((rate, channels), (48_000, 2));
            counter.fetch_add(samples.len(), Ordering::Relaxed);
        })));
        offer(&[0.0; 8], 48_000, 2);
        assert_eq!(heard.load(Ordering::Relaxed), 8);
        set(None);
        offer(&[0.0; 8], 48_000, 2);
        assert_eq!(heard.load(Ordering::Relaxed), 8);
    }
}
