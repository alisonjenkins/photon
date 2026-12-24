//! How much of the decoders' time one track takes.
//!
//! A packet that is slow to decode crashes nothing and may well be refused, so counting
//! crashes never catches a stream made of them. While it shares a child, everyone else waits.

use std::time::{Duration, Instant};

use crate::wire::MediaKind;

/// A track may use half of the time that passes. An ordinary one uses a few percent.
const SHARE: u32 = 2;
/// A picture is worth this much time to a track that has a child of its own, where nobody
/// waits for it: a stream this machine is too slow for goes on as long as it is something to
/// look at.
const PICTURE: Duration = Duration::from_millis(250);

/// Time used beyond the track's share, up to now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spent {
    over: Duration,
    at: Option<Instant>,
}

impl Spent {
    /// Count a packet that took `took` and was done at `now`. Returns whether the track has
    /// had more than it may.
    pub fn add(
        &mut self,
        kind: MediaKind,
        took: Duration,
        picture_alone: bool,
        now: Instant,
    ) -> bool {
        // Time passes for the track while its packet is decoded, too.
        let passed = self.at.map_or(took, |at| now.saturating_duration_since(at));
        self.at = Some(now);
        let worth = if picture_alone {
            PICTURE
        } else {
            Duration::ZERO
        };
        self.over = self
            .over
            .saturating_add(took)
            .saturating_sub(passed.checked_div(SHARE).unwrap_or_default())
            .saturating_sub(worth);
        self.over > allowance(kind)
    }

    /// Whether it is far enough over its share to be remembered when the stream is published
    /// again.
    pub fn is_much(&self) -> bool {
        self.over > PICTURE
    }
}

/// How far over its share a track may get: a burst of large pictures, or a moment in which
/// the machine is busy with something else.
const fn allowance(kind: MediaKind) -> Duration {
    match kind {
        MediaKind::Audio => Duration::from_secs(2),
        MediaKind::Video | MediaKind::VideoOnCard => Duration::from_secs(3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds until a track is over when each packet takes `took` and is followed by `pause`,
    /// or `None` if it is not within ten minutes.
    fn over_after(took: u64, pause: u64, picture_alone: bool) -> Option<u64> {
        let start = Instant::now();
        let mut now = start;
        let mut spent = Spent::default();
        while now.duration_since(start) < Duration::from_mins(10) {
            let took = Duration::from_millis(took);
            now = now.checked_add(took)?;
            if spent.add(MediaKind::Video, took, picture_alone, now) {
                return Some(now.duration_since(start).as_secs());
            }
            now = now.checked_add(Duration::from_millis(pause))?;
        }
        None
    }

    #[test]
    fn a_track_within_its_share_goes_on_for_ever() {
        assert_eq!(over_after(5, 28, false), None);
        assert_eq!(over_after(16, 17, false), None, "a very large one");
    }

    #[test]
    fn a_track_that_takes_all_the_time_is_over_in_seconds() {
        assert_eq!(over_after(33, 0, false), Some(6));
        assert_eq!(over_after(1900, 0, false), Some(7));
    }

    #[test]
    fn alone_it_may_be_slow_if_it_shows_something() {
        assert_eq!(over_after(400, 0, true), None);
        assert!(over_after(1000, 0, true).is_some());
    }
}
