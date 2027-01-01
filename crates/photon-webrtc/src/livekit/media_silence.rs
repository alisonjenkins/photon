//! How long nothing at all has come in on a media connection.
//!
//! An SFU that is there is heard every few seconds even in a silent call, as both ends keep
//! checking the path between them. ICE only gives a path up after some twenty seconds.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A longer time than this between two looks means the loop itself was held up. What came in
/// meanwhile still waits in the socket, so that time says nothing about the SFU.
const HELD_UP: Duration = Duration::from_secs(1);

/// The silence on one connection, for other threads to read.
#[derive(Debug, Clone, Default)]
pub struct MediaSilence(Arc<AtomicU64>);

impl MediaSilence {
    /// How long nothing has come. Zero until something came for the first time: a connection
    /// with no tracks may never be set up.
    #[must_use]
    pub fn lasts(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::Relaxed))
    }
}

/// The I/O loop's side of [`MediaSilence`].
#[derive(Debug)]
pub(super) struct Listening {
    silence: MediaSilence,
    /// How many datagrams had come at the last look.
    came: u64,
    heard_at: Option<Instant>,
    looked_at: Instant,
}

impl Listening {
    pub(super) const fn new(silence: MediaSilence, now: Instant) -> Self {
        Self {
            silence,
            came: 0,
            heard_at: None,
            looked_at: now,
        }
    }

    /// Notes at `now` that `came` datagrams have come in so far.
    pub(super) fn look(&mut self, now: Instant, came: u64) {
        let since_last_look = now.saturating_duration_since(self.looked_at);
        self.looked_at = now;
        if came != self.came {
            self.came = came;
            self.heard_at = Some(now);
        } else if since_last_look > HELD_UP {
            self.heard_at = self.heard_at.and_then(|at| at.checked_add(since_last_look));
        }
        let lasts = self
            .heard_at
            .map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let ms = u64::try_from(lasts.as_millis()).unwrap_or(u64::MAX);
        self.silence.0.store(ms, Ordering::Relaxed);
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::*;

    struct Loop {
        listening: Listening,
        silence: MediaSilence,
        now: Instant,
        came: u64,
    }

    impl Loop {
        fn new() -> Self {
            let now = Instant::now();
            let silence = MediaSilence::default();
            Self {
                listening: Listening::new(silence.clone(), now),
                silence,
                now,
                came: 0,
            }
        }

        /// Turns of 20 ms for `time` in which nothing comes.
        fn nothing_for(&mut self, time: Duration) -> Duration {
            let end = self.now + time;
            while self.now < end {
                self.now += Duration::from_millis(20);
                self.listening.look(self.now, self.came);
            }
            self.silence.lasts()
        }

        fn something(&mut self) -> Duration {
            self.came += 3;
            self.listening.look(self.now, self.came);
            self.silence.lasts()
        }
    }

    const TEN: Duration = Duration::from_secs(10);

    #[test]
    fn silence_lasts_until_something_comes() {
        let mut turns = Loop::new();
        turns.something();
        assert_eq!(turns.nothing_for(TEN), TEN);
        assert_eq!(turns.something(), Duration::ZERO);
        assert_eq!(turns.nothing_for(TEN), TEN);
    }

    #[test]
    fn a_connection_that_never_heard_anything_is_not_silent() {
        assert_eq!(Loop::new().nothing_for(TEN), Duration::ZERO);
    }

    #[test]
    fn a_loop_that_was_held_up_does_not_count_that_time() {
        let mut turns = Loop::new();
        turns.something();
        turns.nothing_for(Duration::from_secs(2));
        turns.now += Duration::from_secs(600);
        assert_eq!(
            turns.nothing_for(Duration::from_secs(3)),
            Duration::from_millis(4_980),
            "the turn that was held up is not counted either"
        );
    }
}
