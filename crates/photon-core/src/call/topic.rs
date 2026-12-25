//! What the running call is about (spec 021 B34).
//!
//! Each device says in its membership what its user last wrote. The newest of all counts. When
//! the device that says it leaves, another takes it over, so people who join later still see it.
//! The rest wait their turn, so usually one alone sends its membership again for that.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_matrixrtc::topic::CallTopic;
use photon_platform::call_media::ParticipantId;

use super::participants::Joined;

/// A topic from further ahead than this is ignored: it could never be replaced.
const CLOCK_SLACK: Duration = Duration::from_mins(5);

/// How long each device waits before the next one in line, to take a topic over.
const TURN: Duration = Duration::from_secs(5);

/// The topic of the running call: what this device says of it, and what counts.
#[derive(Debug, Default)]
pub struct TopicControl(Mutex<Topics>);

#[derive(Debug, Default)]
struct Topics {
    /// What this device's membership says.
    own: Option<CallTopic>,
    /// The newest anyone said.
    newest: Option<CallTopic>,
    /// Nobody in the call says the newest any more: when this device takes it over, in Unix
    /// milliseconds.
    take_over_at: Option<u64>,
}

impl TopicControl {
    fn lock(&self) -> MutexGuard<'_, Topics> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new call starts without a topic.
    pub fn reset(&self) {
        *self.lock() = Topics::default();
    }

    /// The user wrote `text`, at `now_ms`. Empty text takes the topic away.
    pub fn set(&self, text: &str, now_ms: u64) {
        let mut topics = self.lock();
        // Newer than what it replaces, also when that came from a clock ahead of ours.
        let after = topics
            .newest
            .as_ref()
            .map_or(0, |topic| topic.at_ms().saturating_add(1));
        let topic = CallTopic::new(text, now_ms.max(after));
        topics.own = Some(topic.clone());
        topics.newest = Some(topic);
        topics.take_over_at = None;
    }

    /// What the memberships of the `others` say at `now_ms`. `own` is this device.
    pub fn heard(&self, others: &[Joined], own: &ParticipantId, now_ms: u64) {
        let said = newest_of(others, now_ms);
        let mut topics = self.lock();
        let known = topics.newest.as_ref().map(CallTopic::at_ms);
        if let Some(said) = said
            && known.is_none_or(|known| said.at_ms() > known)
        {
            topics.newest = Some(said.clone());
        }
        let held = topics.newest.as_ref().is_none_or(|newest| {
            newest.text().is_empty() || said == Some(newest) || topics.own.as_ref() == Some(newest)
        });
        if held {
            topics.take_over_at = None;
        } else if topics.take_over_at.is_none() {
            let id = |of: &ParticipantId| (of.user_id.clone(), of.device_id.clone());
            let before_us = others
                .iter()
                .filter(|join| id(&join.participant) < id(own))
                .count();
            let turn = u64::try_from(before_us).unwrap_or(u64::MAX);
            let wait = millis(TURN).saturating_mul(turn);
            topics.take_over_at = Some(now_ms.saturating_add(wait));
        }
    }

    /// Take a topic over whose device left, once it is this device's turn.
    #[allow(clippy::assigning_clones, reason = "both are behind one guard")]
    pub fn tick(&self, now_ms: u64) {
        let mut topics = self.lock();
        if topics.take_over_at.is_none_or(|at| at > now_ms) {
            return;
        }
        topics.take_over_at = None;
        topics.own = topics.newest.clone();
        drop(topics);
        tracing::info!("took over the call's topic from a device that left");
    }

    /// What this device's membership says.
    #[must_use]
    pub fn own(&self) -> Option<CallTopic> {
        self.lock().own.clone()
    }

    /// The topic to show; `None` when there is none, or it was taken away.
    #[must_use]
    pub fn shown(&self) -> Option<String> {
        self.lock()
            .newest
            .as_ref()
            .map(|topic| topic.text().to_owned())
            .filter(|text| !text.is_empty())
    }
}

/// The newest topic the memberships of `joined` say at `now_ms`.
fn newest_of(joined: &[Joined], now_ms: u64) -> Option<&CallTopic> {
    let latest = now_ms.saturating_add(millis(CLOCK_SLACK));
    joined
        .iter()
        .filter_map(|join| join.topic.as_ref())
        .filter(|topic| topic.at_ms() <= latest)
        .max_by_key(|topic| topic.at_ms())
}

/// What a call with `joined` in it is about at `now_ms`, for someone who is not in it.
#[must_use]
pub fn topic_of(joined: &[Joined], now_ms: u64) -> Option<String> {
    newest_of(joined, now_ms)
        .map(|topic| topic.text().to_owned())
        .filter(|text| !text.is_empty())
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::door::Door;
    use crate::call::participants::JoinEpoch;

    const NOW: u64 = 1_000_000;

    fn device(name: &str) -> ParticipantId {
        ParticipantId {
            user_id: format!("@{name}:x"),
            device_id: "D".to_owned(),
        }
    }

    fn says(name: &str, topic: Option<(&str, u64)>) -> Joined {
        Joined {
            participant: device(name),
            topic: topic.map(|(text, at)| CallTopic::new(text, at)),
            epoch: JoinEpoch::default(),
            door: Door::Open,
            identities: Vec::new(),
            music: false,
            sfu: None,
        }
    }

    #[test]
    fn the_topic_written_last_counts_whoever_wrote_it() {
        let topic = TopicControl::default();
        let me = device("me");
        topic.set("Mine", 10);
        assert_eq!(topic.shown().as_deref(), Some("Mine"));
        topic.heard(&[says("a", Some(("Older", 5)))], &me, NOW);
        assert_eq!(topic.shown().as_deref(), Some("Mine"));
        topic.heard(&[says("a", Some(("Newer", 20)))], &me, NOW);
        assert_eq!(topic.shown().as_deref(), Some("Newer"));
        topic.heard(&[says("a", Some(("", 30)))], &me, NOW);
        assert_eq!(topic.shown(), None, "taken away");
    }

    #[test]
    fn a_topic_from_a_fast_clock_can_be_replaced_and_one_from_the_far_future_is_ignored() {
        let topic = TopicControl::default();
        let me = device("me");
        topic.heard(&[says("a", Some(("Ahead", NOW + 1000)))], &me, NOW);
        topic.set("Mine", NOW);
        assert_eq!(topic.shown().as_deref(), Some("Mine"));
        topic.heard(&[says("a", Some(("Ahead", NOW + 1000)))], &me, NOW);
        assert_eq!(topic.shown().as_deref(), Some("Mine"));
        topic.heard(&[says("a", Some(("Stuck", u64::MAX)))], &me, NOW);
        assert_eq!(topic.shown().as_deref(), Some("Mine"));
    }

    #[test]
    fn when_the_device_that_says_it_leaves_the_first_in_line_takes_it_over() {
        let raid = Some(("Raid", 5));
        let first = TopicControl::default();
        first.heard(&[says("setter", raid), says("b", None)], &device("a"), NOW);
        first.heard(&[says("b", None)], &device("a"), NOW);
        first.tick(NOW);
        assert_eq!(first.own(), Some(CallTopic::new("Raid", 5)));

        let second = TopicControl::default();
        second.heard(&[says("a", None), says("setter", raid)], &device("b"), NOW);
        second.heard(&[says("a", None)], &device("b"), NOW);
        second.tick(NOW);
        assert_eq!(second.shown().as_deref(), Some("Raid"), "shown meanwhile");
        assert_eq!(second.own(), None, "not its turn yet");
        second.heard(&[says("a", raid)], &device("b"), NOW + 1000);
        second.tick(NOW + 60_000);
        assert_eq!(second.own(), None, "the first in line did");
    }

    #[test]
    fn the_next_in_line_takes_it_over_when_the_first_does_not() {
        let topic = TopicControl::default();
        let raid = Some(("Raid", 5));
        topic.heard(&[says("a", None), says("setter", raid)], &device("b"), NOW);
        topic.heard(&[says("a", None)], &device("b"), NOW);
        topic.tick(NOW + 4_999);
        assert_eq!(topic.own(), None);
        topic.tick(NOW + 5_000);
        assert_eq!(topic.own(), Some(CallTopic::new("Raid", 5)));
    }

    #[test]
    fn a_topic_taken_away_is_not_taken_over() {
        let topic = TopicControl::default();
        topic.heard(&[says("a", Some(("", 5)))], &device("b"), NOW);
        topic.heard(&[], &device("b"), NOW);
        topic.tick(NOW + 60_000);
        assert_eq!(topic.own(), None);
    }
}
