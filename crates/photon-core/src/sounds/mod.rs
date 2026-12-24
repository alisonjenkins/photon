//! Sound effects: which sound a change calls for, and whether it should play now.
//!
//! The core decides; a GUI only plays. [`call::sound_of`] reads two snapshots of the call and
//! names the sound the change calls for. [`Gate`] checks a sound against the user's
//! [`SoundPrefs`] and drops a repeat that comes too soon after the same sound. The samples
//! come from [`synth`], made once from a few sine tones.
//!
//! Time is a [`Duration`] from any fixed start the caller picks, never `Instant`, so this
//! builds for the browser too.

pub(crate) mod board;
pub mod call;
pub mod own;
pub mod synth;

use std::collections::HashMap;
use std::time::Duration;

pub use photon_api::sounds::SoundId;

use crate::call::members::CallMembers;
pub use crate::settings::sections::sounds::SoundPrefs;

/// A sound played again sooner than this after itself is dropped: a burst of mentions as sync
/// catches up, or a member whose tracks drop and come straight back, is one sound.
///
/// Only muting and unmuting sound each time.
pub const REPEAT_GAP: Duration = Duration::from_millis(800);

/// The sound for the held call going from `before` to `after`, if any.
///
/// This device joining or leaving is the sound on its own; the people already in the call it
/// joined are not each announced. While the call is held, a person (counted once, however many
/// devices they have, and never this user's own other devices) arriving plays the join sound
/// and one going plays the leave sound. Arrivals win when both happen in one change.
#[must_use]
pub fn call_change(before: &CallMembers, after: &CallMembers) -> Option<SoundId> {
    match (&before.own, &after.own) {
        (None, None) => None,
        (None, Some(_)) => Some(SoundId::CallJoin),
        (Some(_), None) => Some(SoundId::CallLeave),
        (Some(_), Some(own)) => {
            let people = |members: &CallMembers| -> Vec<String> {
                let mut users: Vec<String> = members
                    .others
                    .iter()
                    .filter(|other| other.user_id != own.user_id)
                    .map(|other| other.user_id.clone())
                    .collect();
                users.sort_unstable();
                users.dedup();
                users
            };
            let was = people(before);
            let now = people(after);
            if now.iter().any(|user| !was.contains(user)) {
                Some(SoundId::CallJoin)
            } else if was.iter().any(|user| !now.contains(user)) {
                Some(SoundId::CallLeave)
            } else {
                None
            }
        }
    }
}

/// Decides whether a sound plays: the user's switches, then the repeat gap.
#[derive(Debug, Default, Clone)]
pub struct Gate {
    last: HashMap<SoundId, Duration>,
}

impl Gate {
    /// The gain to play `sound` at, if it should play at `now`. A sound let through counts
    /// toward the repeat gap; one the user switched off does not.
    pub fn allow(&mut self, sound: SoundId, prefs: SoundPrefs, now: Duration) -> Option<f32> {
        if !prefs.wants(sound) {
            return None;
        }
        // Muted, unmuted and muted again at once: the last sound heard has to be the true one.
        let every_time = matches!(sound, SoundId::Mute | SoundId::Unmute);
        if !every_time
            && let Some(last) = self.last.get(&sound)
            && now.saturating_sub(*last) < REPEAT_GAP
        {
            return None;
        }
        self.last.insert(sound, now);
        Some(prefs.gain())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use photon_platform::call_media::ParticipantId;

    use super::*;

    fn id(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn held(others: &[ParticipantId]) -> CallMembers {
        CallMembers {
            own: Some(id("@me:x", "ME")),
            others: others.to_vec(),
        }
    }

    #[test]
    fn joining_a_call_is_one_join_sound_and_leaving_one_leave_sound() {
        let full = held(&[id("@a:x", "A"), id("@b:x", "B")]);
        assert_eq!(
            call_change(&CallMembers::default(), &full),
            Some(SoundId::CallJoin)
        );
        assert_eq!(
            call_change(&full, &CallMembers::default()),
            Some(SoundId::CallLeave)
        );
        assert_eq!(
            call_change(&CallMembers::default(), &CallMembers::default()),
            None
        );
    }

    #[test]
    fn someone_arriving_or_going_while_in_the_call_is_heard() {
        let one = held(&[id("@a:x", "A")]);
        let two = held(&[id("@a:x", "A"), id("@b:x", "B")]);
        assert_eq!(call_change(&one, &two), Some(SoundId::CallJoin));
        assert_eq!(call_change(&two, &one), Some(SoundId::CallLeave));
        assert_eq!(call_change(&two, &two), None);
    }

    #[test]
    fn a_second_device_of_someone_already_in_or_of_this_user_is_silent() {
        let one = held(&[id("@a:x", "A")]);
        let a_twice = held(&[id("@a:x", "A"), id("@a:x", "A2")]);
        let own_other = held(&[id("@a:x", "A"), id("@me:x", "PHONE")]);
        assert_eq!(call_change(&one, &a_twice), None);
        assert_eq!(call_change(&a_twice, &one), None);
        assert_eq!(call_change(&one, &own_other), None);
    }

    #[test]
    fn a_swap_in_one_change_plays_the_join() {
        let a = held(&[id("@a:x", "A")]);
        let b = held(&[id("@b:x", "B")]);
        assert_eq!(call_change(&a, &b), Some(SoundId::CallJoin));
    }

    #[test]
    fn a_repeat_too_soon_is_dropped_but_other_sounds_are_not() {
        let mut gate = Gate::default();
        let prefs = SoundPrefs::default();
        let start = Duration::from_secs(5);
        let half = start + REPEAT_GAP / 2;
        assert!(gate.allow(SoundId::Mention, prefs, start).is_some());
        assert!(gate.allow(SoundId::Mention, prefs, half).is_none());
        assert!(gate.allow(SoundId::CallJoin, prefs, half).is_some());
        assert!(
            gate.allow(SoundId::Mention, prefs, start + REPEAT_GAP)
                .is_some()
        );
    }

    #[test]
    fn a_switched_off_sound_is_dropped_and_does_not_hold_back_the_next() {
        let mut gate = Gate::default();
        let off = SoundPrefs {
            mentions: false,
            ..SoundPrefs::default()
        };
        let on = SoundPrefs::default();
        assert!(gate.allow(SoundId::Mention, off, Duration::ZERO).is_none());
        assert!(gate.allow(SoundId::Mention, on, Duration::ZERO).is_some());
    }

    #[test]
    fn a_sound_plays_at_the_volume_set() {
        let quiet = SoundPrefs {
            volume: 25,
            ..SoundPrefs::default()
        };
        let gain = Gate::default().allow(SoundId::CallLeave, quiet, Duration::ZERO);
        assert!((gain.unwrap() - 0.25).abs() < 1e-6);
    }
}
