//! The remote tracks to subscribe to again, each on its own backoff.
//!
//! A Matrix membership often lands before that device joins the SFU, so a refused subscribe
//! is retried. A device that never joins (one replaced by a new sign-in keeps its membership
//! for hours) would be retried every tick for all that time, so each retry waits twice as long
//! as the last, up to [`LONGEST_RETRY`]. A participant the SFU reports present is retried at
//! once, whatever their wait: the backoff costs only the devices that are not there.

use std::time::Duration;

use photon_platform::call_media::{ParticipantId, TrackKind};

/// The wait before the first retry.
pub const FIRST_RETRY: Duration = Duration::from_secs(1);
/// The longest wait between two retries.
pub const LONGEST_RETRY: Duration = Duration::from_secs(30);
/// Somebody whose retries have come to wait this long is not on their way to the SFU: they were
/// looked for over seven seconds.
const NOT_COMING: Duration = Duration::from_secs(8);

/// One track waiting for its participant to reach the SFU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub participant: ParticipantId,
    pub track: TrackKind,
    /// How long this entry waited last.
    wait: Duration,
    /// When it may be retried, on the call's clock.
    due: Duration,
}

/// Every track to retry.
#[derive(Debug, Default)]
pub struct Waiting {
    entries: Vec<Entry>,
}

impl Waiting {
    /// Waits for `track` of `participant`, the first retry [`FIRST_RETRY`] after `now`. A track
    /// already waiting keeps its place.
    pub fn add(&mut self, participant: ParticipantId, track: TrackKind, now: Duration) {
        if self.contains(&participant, track) {
            return;
        }
        self.entries.push(Entry {
            participant,
            track,
            wait: FIRST_RETRY,
            due: now.saturating_add(FIRST_RETRY),
        });
    }

    #[must_use]
    pub fn contains(&self, participant: &ParticipantId, track: TrackKind) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.participant == *participant && entry.track == track)
    }

    /// Those who were looked for on the SFU for a while and are not there, each once, sorted.
    #[must_use]
    pub fn not_there(&self) -> Vec<ParticipantId> {
        let long = self.entries.iter().filter(|entry| entry.wait >= NOT_COMING);
        let mut people: Vec<ParticipantId> = long.map(|entry| entry.participant.clone()).collect();
        people.sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
        people.dedup();
        people
    }

    /// Keeps only the tracks of participants `keep` holds.
    pub fn retain(&mut self, mut keep: impl FnMut(&ParticipantId) -> bool) {
        self.entries.retain(|entry| keep(&entry.participant));
    }

    /// Takes out the entries due by `now`, and those of anyone `on_sfu` says is there.
    pub fn take_due(
        &mut self,
        now: Duration,
        on_sfu: impl Fn(&ParticipantId) -> bool,
    ) -> Vec<Entry> {
        let (due, rest) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|entry| entry.due <= now || on_sfu(&entry.participant));
        self.entries = rest;
        due
    }

    /// Puts back an entry whose retry was refused again, to wait twice as long as it last did,
    /// at most [`LONGEST_RETRY`].
    pub fn again(&mut self, entry: Entry, now: Duration) {
        let wait = entry.wait.saturating_mul(2).min(LONGEST_RETRY);
        if self.contains(&entry.participant, entry.track) {
            return;
        }
        self.entries.push(Entry {
            wait,
            due: now.saturating_add(wait),
            ..entry
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer() -> ParticipantId {
        ParticipantId {
            user_id: "@peer:example.test".to_owned(),
            device_id: "PEERDEVICE".to_owned(),
        }
    }

    const fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn nobody(_: &ParticipantId) -> bool {
        false
    }

    #[test]
    fn a_new_entry_is_due_after_the_first_wait() {
        let mut waiting = Waiting::default();
        waiting.add(peer(), TrackKind::Camera, secs(10));
        assert!(waiting.take_due(secs(10), nobody).is_empty());
        assert_eq!(waiting.take_due(secs(11), nobody).len(), 1);
        assert!(!waiting.contains(&peer(), TrackKind::Camera));
    }

    #[test]
    fn each_refusal_doubles_the_wait_up_to_the_longest() {
        let mut waiting = Waiting::default();
        waiting.add(peer(), TrackKind::Camera, Duration::ZERO);
        let mut now = Duration::ZERO;
        let mut waits = Vec::new();
        for _ in 0..8 {
            let before = now;
            loop {
                now += secs(1);
                let due = waiting.take_due(now, nobody);
                if let Some(entry) = due.into_iter().next() {
                    waiting.again(entry, now);
                    break;
                }
            }
            waits.push(now.saturating_sub(before).as_secs());
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn someone_on_the_sfu_is_due_at_once() {
        let mut waiting = Waiting::default();
        waiting.add(peer(), TrackKind::Camera, secs(0));
        let entry = waiting.take_due(secs(1), nobody).remove(0);
        waiting.again(entry, secs(1));
        assert!(waiting.take_due(secs(2), nobody).is_empty());
        assert_eq!(waiting.take_due(secs(2), |p| *p == peer()).len(), 1);
    }

    #[test]
    fn adding_a_waiting_track_keeps_its_backoff() {
        let mut waiting = Waiting::default();
        waiting.add(peer(), TrackKind::Camera, secs(0));
        let entry = waiting.take_due(secs(1), nobody).remove(0);
        waiting.again(entry, secs(1));
        waiting.add(peer(), TrackKind::Camera, secs(1));
        assert!(
            waiting.take_due(secs(2), nobody).is_empty(),
            "the wait was reset"
        );
    }

    #[test]
    fn retain_drops_those_who_left() {
        let mut waiting = Waiting::default();
        waiting.add(peer(), TrackKind::Camera, secs(0));
        waiting.add(peer(), TrackKind::Microphone, secs(0));
        waiting.retain(|p| *p != peer());
        assert!(waiting.take_due(secs(60), nobody).is_empty());
    }
}
