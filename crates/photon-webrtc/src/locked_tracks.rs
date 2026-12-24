//! Which inbound tracks keep arriving and cannot be decrypted, so the app can say why someone
//! has no picture or sound.
//!
//! The first frames of a join often come before their key, and one that is late by a moment is
//! no news: a track counts as locked only once [`PATIENCE`] has passed without one frame that
//! opened. A track that stopped arriving, as a muted one does, is not locked either.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long every frame of a track must fail before it counts as locked.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long after its last frame a track still counts as arriving.
const STILL_ARRIVING: Duration = Duration::from_secs(2);

/// The frames of one track that failed since one last opened.
#[derive(Debug, Clone, Copy)]
struct Failing {
    since: Instant,
    last: Instant,
}

/// The inbound tracks of one connection whose newest frames did not decrypt, by `mid`.
#[derive(Debug, Default)]
pub struct LockedTracks {
    failing: Mutex<HashMap<String, Failing>>,
}

impl LockedTracks {
    /// A frame of `mid` arrived at `now` and no key opened it.
    pub fn failed(&self, mid: &str, now: Instant) {
        let mut failing = self.lock();
        match failing.get_mut(mid) {
            Some(track) if arriving(track, now) => track.last = now,
            Some(track) => {
                *track = Failing {
                    since: now,
                    last: now,
                }
            }
            None => {
                failing.insert(
                    mid.to_owned(),
                    Failing {
                        since: now,
                        last: now,
                    },
                );
            }
        }
    }

    /// A frame of `mid` decrypted.
    pub fn opened(&self, mid: &str) {
        self.lock().remove(mid);
    }

    /// The tracks that are locked at `now`, in no set order.
    #[must_use]
    pub fn at(&self, now: Instant) -> Vec<String> {
        self.lock()
            .iter()
            .filter(|(_, track)| {
                arriving(track, now) && now.saturating_duration_since(track.since) >= PATIENCE
            })
            .map(|(mid, _)| mid.clone())
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Failing>> {
        self.failing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn arriving(track: &Failing, now: Instant) -> bool {
    now.saturating_duration_since(track.last) <= STILL_ARRIVING
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tracks` with a failed frame of `mid` every second from `from` to `to` after `start`.
    fn fail(tracks: &LockedTracks, start: Instant, from: u64, to: u64) {
        for second in from..=to {
            tracks.failed("1", at(start, second));
        }
    }

    fn at(start: Instant, second: u64) -> Instant {
        start.checked_add(Duration::from_secs(second)).unwrap_or(start)
    }

    #[test]
    fn a_track_is_locked_once_it_failed_for_a_while() {
        let (tracks, start) = (LockedTracks::default(), Instant::now());
        fail(&tracks, start, 0, 2);
        assert!(tracks.at(at(start, 2)).is_empty(), "its key may be on its way");
        fail(&tracks, start, 3, 3);
        assert_eq!(tracks.at(at(start, 3)), ["1"]);
    }

    #[test]
    fn a_frame_that_opens_unlocks_the_track_and_starts_the_wait_again() {
        let (tracks, start) = (LockedTracks::default(), Instant::now());
        fail(&tracks, start, 0, 5);
        tracks.opened("1");
        assert!(tracks.at(at(start, 5)).is_empty());
        fail(&tracks, start, 6, 8);
        assert!(tracks.at(at(start, 8)).is_empty());
        fail(&tracks, start, 9, 9);
        assert_eq!(tracks.at(at(start, 9)), ["1"]);
    }

    #[test]
    fn a_track_that_stopped_arriving_is_not_locked() {
        let (tracks, start) = (LockedTracks::default(), Instant::now());
        fail(&tracks, start, 0, 4);
        assert_eq!(tracks.at(at(start, 6)), ["1"]);
        assert!(tracks.at(at(start, 7)).is_empty());
        // Unmuted later: its key gets the same time to arrive as at first.
        fail(&tracks, start, 20, 22);
        assert!(tracks.at(at(start, 22)).is_empty());
    }
}
