//! People the user hears over the others: while one of them speaks, everyone else in the call
//! plays quieter, on this device alone (spec 021 B32).

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use photon_platform::call_media::ParticipantId;

use super::stage::Speakers;

/// What is left of the others' volume, in percent.
const LEFT: u16 = 20;
/// How long the others stay quiet after the last word, so that a breath does not bring them
/// back.
const HOLD: Duration = Duration::from_millis(1200);

/// Whom the user hears over the others, by user id. Every call follows it.
#[derive(Debug, Default)]
pub struct HeardFirst(Mutex<BTreeSet<String>>);

impl HeardFirst {
    pub fn set(&self, people: BTreeSet<String>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = people;
    }

    #[must_use]
    pub fn people(&self) -> BTreeSet<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

/// Who plays quieter now, in one call.
#[derive(Debug, Default)]
pub struct Quieted {
    people: BTreeSet<String>,
    /// Those a stage leaves to listen: nobody hears them.
    silent: BTreeSet<String>,
    until: Option<Duration>,
}

impl Quieted {
    /// Follows who of `present` is `speaking` at `now`. Returns whose volume changed.
    pub fn follow(
        &mut self,
        first: &BTreeSet<String>,
        speaking: &[ParticipantId],
        present: &[ParticipantId],
        now: Duration,
    ) -> Vec<String> {
        if speaking.iter().any(|speaker| first.contains(&speaker.user_id)) {
            self.until = Some(now.saturating_add(HOLD));
        }
        let holds = !first.is_empty() && self.until.is_some_and(|until| now < until);
        let quiet: BTreeSet<String> = present
            .iter()
            .filter(|other| holds && !first.contains(&other.user_id))
            .map(|other| other.user_id.clone())
            .collect();
        let changed = quiet.symmetric_difference(&self.people).cloned().collect();
        self.people = quiet;
        changed
    }

    /// Silences whoever of `present` is not among the `speakers`. Returns whose volume changed.
    pub fn stage(&mut self, speakers: &Speakers, present: &[ParticipantId]) -> Vec<String> {
        let silent: BTreeSet<String> = present
            .iter()
            .filter(|other| !speakers.hears(&other.user_id))
            .map(|other| other.user_id.clone())
            .collect();
        let changed = silent.symmetric_difference(&self.silent).cloned().collect();
        self.silent = silent;
        changed
    }

    /// What `user_id` plays at, whose volume the user set to `percent`.
    #[must_use]
    pub fn percent(&self, user_id: &str, percent: u16) -> u16 {
        if self.silent.contains(user_id) {
            0
        } else if self.people.contains(user_id) {
            percent.saturating_mul(LEFT).div_euclid(100)
        } else {
            percent
        }
    }

    /// The people who play quieter now.
    pub fn people(&self) -> impl Iterator<Item = &str> {
        self.people.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Duration = Duration::from_secs(5);

    fn who(user: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: "D".to_owned(),
        }
    }

    fn first(users: &[&str]) -> BTreeSet<String> {
        users.iter().map(|user| (*user).to_owned()).collect()
    }

    #[test]
    fn the_others_go_quiet_with_the_first_word_and_come_back_a_moment_after_the_last() {
        let (call, first) = ([who("@gm:x"), who("@bob:x"), who("@amy:x")], first(&["@gm:x"]));
        let mut quieted = Quieted::default();
        assert!(quieted.follow(&first, &[who("@bob:x")], &call, START).is_empty());

        assert_eq!(quieted.follow(&first, &call[..2], &call, START), ["@amy:x", "@bob:x"]);
        assert_eq!(quieted.percent("@bob:x", 50), 10);
        assert_eq!(quieted.percent("@gm:x", 50), 50);

        let breath = START.saturating_add(Duration::from_millis(1100));
        assert!(quieted.follow(&first, &[], &call, breath).is_empty());
        let after = START.saturating_add(HOLD);
        assert_eq!(quieted.follow(&first, &[], &call, after), ["@amy:x", "@bob:x"]);
        assert_eq!(quieted.percent("@bob:x", 50), 50);
    }

    #[test]
    fn a_stage_silences_the_listeners_until_they_may_speak() {
        let call = [who("@gm:x"), who("@bob:x")];
        let mut quieted = Quieted::default();
        assert!(quieted.stage(&Speakers::default(), &call).is_empty());
        let gm = Speakers::only(first(&["@gm:x"]));
        assert_eq!(quieted.stage(&gm, &call), ["@bob:x"]);
        assert_eq!(quieted.percent("@bob:x", 150), 0);
        assert_eq!(quieted.percent("@gm:x", 150), 150);
        assert!(quieted.stage(&gm, &call).is_empty());
        let both = Speakers::only(first(&["@bob:x", "@gm:x"]));
        assert_eq!(quieted.stage(&both, &call), ["@bob:x"]);
        assert_eq!(quieted.percent("@bob:x", 150), 150);
    }

    #[test]
    fn someone_who_joins_meanwhile_is_quiet_too_and_no_longer_hearing_first_ends_it() {
        let first = first(&["@gm:x"]);
        let mut quieted = Quieted::default();
        let two = [who("@gm:x"), who("@bob:x")];
        quieted.follow(&first, &two[..1], &two, START);
        let three = [who("@gm:x"), who("@bob:x"), who("@amy:x")];
        assert_eq!(quieted.follow(&first, &two[..1], &three, START), ["@amy:x"]);
        let nobody = BTreeSet::new();
        assert_eq!(quieted.follow(&nobody, &two[..1], &three, START), ["@amy:x", "@bob:x"]);
    }
}
