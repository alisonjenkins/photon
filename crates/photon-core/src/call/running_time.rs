//! How long the held call has run, in whole minutes.
//!
//! A call starts with the first person in it, so the start is the earliest join seen among
//! this device and everyone whose media has been here. A membership left behind by a crash
//! says nothing about this call and is not counted. The earliest join is kept when its person
//! leaves.

use photon_platform::call_media::ParticipantId;

use super::participants::Joined;

const MINUTE_MS: u64 = 60_000;

#[derive(Debug, Default, Clone, Copy)]
pub struct CallLength {
    /// The earliest join seen, in Unix milliseconds.
    started_ms: Option<u64>,
    /// The minutes last read with [`Self::moved_on`].
    told: Option<u64>,
}

impl CallLength {
    /// This device is in the call at `now_ms`, with `joined` in the room's list and the media
    /// of `others` here.
    pub fn follow(&mut self, now_ms: u64, joined: &[Joined], others: &[ParticipantId]) {
        let theirs = joined
            .iter()
            .filter(|join| others.contains(&join.participant))
            .map(|join| join.epoch.created_ts_ms)
            // 0 when the membership does not say.
            .filter(|created| *created != 0)
            .min();
        let earliest = [self.started_ms, theirs].into_iter().flatten().min();
        self.started_ms = Some(earliest.unwrap_or(now_ms).min(now_ms));
    }

    /// Whole minutes since the start; `None` before the call is up.
    #[must_use]
    pub fn minutes(&self, now_ms: u64) -> Option<u64> {
        let ran = now_ms.saturating_sub(self.started_ms?);
        ran.checked_div(MINUTE_MS)
    }

    /// Whether the minutes changed since the last ask.
    pub fn moved_on(&mut self, now_ms: u64) -> bool {
        let minutes = self.minutes(now_ms);
        std::mem::replace(&mut self.told, minutes) != minutes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::door::Door;
    use crate::call::participants::JoinEpoch;

    const NOW: u64 = 1_000 * MINUTE_MS;

    fn person(name: &str) -> ParticipantId {
        ParticipantId {
            user_id: format!("@{name}:example.org"),
            device_id: "D".to_owned(),
        }
    }

    fn join(name: &str, created_ts_ms: u64) -> Joined {
        Joined {
            participant: person(name),
            epoch: JoinEpoch {
                created_ts_ms,
                member_id: None,
            },
            topic: None,
            door: Door::Open,
            identities: Vec::new(),
            music: false,
            sfu: None,
        }
    }

    #[test]
    fn a_call_alone_runs_from_this_devices_join() {
        let mut length = CallLength::default();
        assert_eq!(length.minutes(NOW), None);
        length.follow(NOW, &[], &[]);
        assert_eq!(length.minutes(NOW + MINUTE_MS - 1), Some(0));
        length.follow(NOW + 3 * MINUTE_MS, &[], &[]);
        assert_eq!(length.minutes(NOW + 3 * MINUTE_MS), Some(3));
    }

    #[test]
    fn a_running_call_runs_from_its_first_join_even_once_that_person_left() {
        let mut length = CallLength::default();
        let joined = [
            join("bob", NOW - 20 * MINUTE_MS),
            join("carol", NOW - 5 * MINUTE_MS),
        ];
        length.follow(NOW, &joined, &[person("bob"), person("carol")]);
        assert_eq!(length.minutes(NOW), Some(20));
        length.follow(NOW, &joined[1..], &[person("carol")]);
        assert_eq!(length.minutes(NOW), Some(20));
    }

    #[test]
    fn a_membership_with_no_media_no_time_or_a_time_to_come_is_not_the_start() {
        let mut length = CallLength::default();
        let joined = [
            join("crashed", NOW - 90 * MINUTE_MS),
            join("sticky", 0),
            join("fast-clock", NOW + 9 * MINUTE_MS),
        ];
        length.follow(NOW, &joined, &[person("sticky"), person("fast-clock")]);
        assert_eq!(length.minutes(NOW), Some(0));
    }

    #[test]
    fn it_moves_on_once_a_minute() {
        let mut length = CallLength::default();
        assert!(!length.moved_on(NOW), "no call yet");
        length.follow(NOW, &[], &[]);
        assert!(length.moved_on(NOW));
        assert!(!length.moved_on(NOW + 1));
        assert!(length.moved_on(NOW + MINUTE_MS));
        assert!(!length.moved_on(NOW + MINUTE_MS + 1));
    }
}
