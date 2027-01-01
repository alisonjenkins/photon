//! What the connection to the SFU carries of the media this device sends.
//!
//! str0m estimates it from when the SFU says each packet arrived. That also has it hand out the
//! packets at the pace the connection takes, with voice before pictures, instead of all at once.
//!
//! It finds out whether there is more room by sending a little more for a moment. The encoders say
//! how much they would use ([`Upload::wish`]), so nothing is sent for room that nobody needs.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use str0m::bwe::Bitrate;
use str0m::bwe::BweKind;

use crate::peer_connection::PeerConnectionInner;

/// What the connection is taken to carry before anything is known.
pub const FIRST_GUESS_KBPS: u32 = 600;
/// What everything beside pictures takes.
const SOUND_KBPS: u32 = 200;
/// A wish is over once it was not said again for so long.
const WISH_LASTS: Duration = Duration::from_secs(2);

/// How long the encoders stay at what a full connection carried before they try for more. It
/// doubles each time the connection is full at about the same again.
const FIRST_HOLD: Duration = Duration::from_secs(20);
const LONGEST_HOLD: Duration = Duration::from_secs(240);
/// How long next to nothing is sent after the connection lost more than half of what it carried,
/// so that what queued up by then is gone soon.
const DRAIN: Duration = Duration::from_millis(1_500);

/// A connection that was full: packets began to queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Full {
    /// What arrived then.
    carried_kbps: u32,
    at: Instant,
    hold: Duration,
}

/// What is known of the connection.
///
/// str0m raises its estimate until packets queue, falls back and begins again. Followed as it
/// is, voice would be late every few seconds. So what a full connection carried is remembered.
#[derive(Debug, Default)]
struct Known {
    /// What str0m said last; 0 while nothing is known.
    estimate_kbps: u32,
    full: Option<Full>,
    /// When it last lost more than half of what it carried just before.
    fell_at: Option<Instant>,
}

/// `percent` of `kbps`.
fn part(kbps: u32, percent: u64) -> u32 {
    u32::try_from(u64::from(kbps).saturating_mul(percent) / 100).unwrap_or(u32::MAX)
}

impl Known {
    fn heard(&mut self, kbps: u32, now: Instant) {
        let before = std::mem::replace(&mut self.estimate_kbps, kbps);
        if kbps < part(before, 88) {
            // str0m falls back to 85% of what arrived. While less was sent than the connection
            // carries less arrived too, so a limit goes down only step by step.
            let arrived = part(kbps, 117);
            let carried_kbps = self
                .full
                .map_or(arrived, |last| arrived.max(part(last.carried_kbps, 85)));
            let again = self
                .full
                .filter(|last| carried_kbps.abs_diff(last.carried_kbps) < last.carried_kbps / 4);
            if self.full.is_none() && kbps < before / 2 {
                self.fell_at = Some(now);
            }
            self.full = Some(Full {
                carried_kbps,
                at: now,
                hold: again.map_or(FIRST_HOLD, |last| {
                    if last.tried_for(now).is_zero() {
                        last.hold
                    } else {
                        last.hold.saturating_mul(2).min(LONGEST_HOLD)
                    }
                }),
            });
        } else if self
            .full
            .is_some_and(|full| kbps > part(full.carried_kbps, 160))
        {
            // It rises to half more than what is sent without a proof. Beyond that, a trial
            // found the room.
            self.full = None;
        }
    }

    fn carries(&self, now: Instant) -> Option<u32> {
        if self.estimate_kbps == 0 {
            return None;
        }
        let most = self.full.map_or(u32::MAX, |full| full.most(now));
        let kbps = self.estimate_kbps.min(most);
        let drains = self
            .fell_at
            .is_some_and(|at| now.saturating_duration_since(at) < DRAIN);
        Some(if drains { part(kbps, 50) } else { kbps })
    }
}

impl Full {
    /// For how long more is tried already; zero while the limit holds.
    fn tried_for(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at)
            .saturating_sub(self.hold)
    }

    /// The most to send at `now`.
    fn most(&self, now: Instant) -> u32 {
        let more = u64::try_from(self.tried_for(now).as_millis() / 250).unwrap_or(u64::MAX);
        part(self.carried_kbps, more.saturating_add(100))
    }
}

/// Shared between the encoders, which read the estimate and say what they would send, and the
/// publisher's loop, which knows the one and looks for the other.
#[derive(Debug)]
pub struct Upload {
    began: Instant,
    known: Mutex<Known>,
    wished_kbps: AtomicU32,
    /// In milliseconds after `began`.
    wished_at: AtomicU64,
}

impl Default for Upload {
    fn default() -> Self {
        Self {
            began: Instant::now(),
            known: Mutex::default(),
            wished_kbps: AtomicU32::new(0),
            wished_at: AtomicU64::new(0),
        }
    }
}

impl Upload {
    /// What the connection carries, in kbit/s; `None` while nothing is known.
    #[must_use]
    pub fn estimate_kbps(&self) -> Option<u32> {
        self.known().carries(Instant::now())
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Look for room for `video_kbps` of pictures, until a while after this was last said.
    pub fn wish(&self, video_kbps: u32) {
        self.wish_at(video_kbps, Instant::now());
    }

    fn millis(&self, now: Instant) -> u64 {
        u64::try_from(now.saturating_duration_since(self.began).as_millis()).unwrap_or(u64::MAX)
    }

    fn wish_at(&self, video_kbps: u32, now: Instant) {
        self.wished_kbps.store(video_kbps, Ordering::Relaxed);
        self.wished_at.store(self.millis(now), Ordering::Relaxed);
    }

    /// What to look for now: nothing unless pictures are sent, and not far beyond where the
    /// connection was full. str0m sends up to twice this for a moment to try it, and that must
    /// not make voice wait.
    fn looked_for(&self, now: Instant) -> u32 {
        let wished = self.wished_kbps.load(Ordering::Relaxed);
        let since = self
            .millis(now)
            .saturating_sub(self.wished_at.load(Ordering::Relaxed));
        if wished == 0 || u128::from(since) >= WISH_LASTS.as_millis() {
            0
        } else {
            let full = self.known().full;
            let most = full.map_or(u32::MAX, |full| part(full.most(now), 150));
            wished.saturating_add(SOUND_KBPS).min(most)
        }
    }

    /// Takes in what str0m says. Its first word is only the guess it began with.
    pub fn heard(&self, kind: &BweKind, now: Instant) {
        let BweKind::Twcc { estimate, .. } = kind else {
            return;
        };
        let kbps = u32::try_from(estimate.as_u64() / 1_000).unwrap_or(u32::MAX);
        let mut known = self.known();
        if kbps == FIRST_GUESS_KBPS && known.estimate_kbps == 0 {
            return;
        }
        known.heard(kbps.max(1), now);
        let (carries, full) = (known.carries(now), known.full);
        drop(known);
        tracing::debug!(kbps, carries, ?full, "the estimate of the upload changed");
    }
}

/// Has the connection look for the room the encoders wish for, if that changed.
pub fn follow_wish(pc: &mut PeerConnectionInner, now: Instant) {
    let Some(upload) = &pc.upload else {
        return;
    };
    let kbps = upload.looked_for(now);
    if pc.upload_looked_for == kbps {
        return;
    }
    pc.upload_looked_for = kbps;
    pc.rtc
        .bwe()
        .set_bitrate(Bitrate::ZERO, Bitrate::kbps(u64::from(kbps)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn twcc(kbps: u64) -> BweKind {
        BweKind::Twcc {
            estimate: Bitrate::kbps(kbps),
            can_probe: true,
        }
    }

    #[test]
    fn the_first_guess_is_not_taken_for_knowledge() {
        let upload = Upload::default();
        let now = upload.began;
        upload.heard(&twcc(u64::from(FIRST_GUESS_KBPS)), now);
        assert_eq!(upload.estimate_kbps(), None);
        upload.heard(&twcc(500), now);
        assert_eq!(upload.estimate_kbps(), Some(500));
        upload.heard(&twcc(u64::from(FIRST_GUESS_KBPS)), now);
        assert_eq!(upload.estimate_kbps(), Some(FIRST_GUESS_KBPS));
    }

    /// A connection that was heard to carry `kbps` one after the other, all `at` once.
    fn heard(known: &mut Known, at: Instant, kbps: &[u32]) {
        for kbps in kbps {
            known.heard(*kbps, at);
        }
    }

    #[test]
    fn what_a_full_connection_carried_is_not_exceeded_until_it_is_tried_again() {
        let (mut known, start) = (Known::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        heard(&mut known, start, &[700, 425]);
        assert_eq!(known.carries(start), Some(425), "the estimate itself is lower");
        heard(&mut known, start, &[700]);
        assert_eq!(known.carries(start), Some(497));
        assert_eq!(known.carries(after(20)), Some(497));
        assert_eq!(known.carries(after(25)), Some(596), "4% more each second");
        assert_eq!(known.carries(after(60)), Some(700));
    }

    #[test]
    fn a_connection_that_is_full_at_the_same_again_is_left_alone_for_longer() {
        let (mut known, start) = (Known::default(), Instant::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        heard(&mut known, start, &[700, 425, 700]);
        heard(&mut known, after(25), &[425, 700]);
        assert_eq!(known.carries(after(65)), Some(497));
        heard(&mut known, after(70), &[425, 700]);
        assert_eq!(known.carries(after(150)), Some(497));
    }

    #[test]
    fn a_limit_goes_down_step_by_step_as_less_arrives_when_less_is_sent() {
        let (mut known, start) = (Known::default(), Instant::now());
        heard(&mut known, start, &[700, 425, 200]);
        assert_eq!(known.carries(start), Some(200));
        heard(&mut known, start, &[600]);
        assert_eq!(known.carries(start), Some(422));
    }

    #[test]
    fn little_more_is_looked_for_than_a_full_connection_carried() {
        let upload = Upload::default();
        let now = upload.began;
        upload.wish_at(1_500, now);
        upload.heard(&twcc(700), now);
        assert_eq!(upload.looked_for(now), 1_700);
        upload.heard(&twcc(425), now);
        assert_eq!(upload.looked_for(now), 745);
    }

    #[test]
    fn room_that_a_trial_found_is_used_at_once() {
        let (mut known, start) = (Known::default(), Instant::now());
        heard(&mut known, start, &[700, 425, 750]);
        assert_eq!(known.carries(start), Some(497));
        heard(&mut known, start, &[1_500]);
        assert_eq!(known.carries(start), Some(1_500));
    }

    #[test]
    fn a_connection_that_suddenly_carries_less_gets_time_to_empty() {
        let (mut known, start) = (Known::default(), Instant::now());
        heard(&mut known, start, &[2_400, 460]);
        assert_eq!(known.carries(start), Some(230));
        assert_eq!(known.carries(start + DRAIN), Some(460));
    }

    #[test]
    fn no_room_is_looked_for_once_no_picture_is_sent() {
        let upload = Upload::default();
        let now = upload.began;
        assert_eq!(upload.looked_for(now), 0);
        upload.wish_at(1_500, now);
        assert_eq!(upload.looked_for(now), 1_700);
        assert_eq!(upload.looked_for(now + Duration::from_secs(1)), 1_700);
        assert_eq!(upload.looked_for(now + WISH_LASTS), 0);
        upload.wish_at(0, now);
        assert_eq!(upload.looked_for(now), 0);
    }
}
