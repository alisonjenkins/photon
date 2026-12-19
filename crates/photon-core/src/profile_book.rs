//! Which profiles are held, and when to ask for one again (spec 018).
//!
//! A card must open at once (FR-003), so it shows what is held and asks for a fresh copy in
//! the background: a held profile is shown while it is refreshed, never blanked. One request
//! per person runs at a time, a refused one is not retried at once, and the book forgets the
//! people looked at longest ago once it is full, so it never grows with every name scrolled
//! past.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use web_time::Instant;

use crate::profile::Profile;

/// How long a fetched profile is trusted before a card asks again.
pub const FRESH_FOR: Duration = Duration::from_mins(10);
/// How long after a refused request a card may ask again.
pub const RETRY_AFTER: Duration = Duration::from_mins(1);
/// How many people's profiles are held.
pub const CAPACITY: usize = 256;

/// What a card shows for a person now, and whether it should ask their server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    /// The profile held, fresh or not; `None` when nothing has arrived yet.
    pub show: Option<Arc<Profile>>,
    /// Ask for the profile now. The caller reports the answer with [`ProfileBook::settle`].
    pub fetch: bool,
}

#[derive(Debug, Clone)]
struct Held {
    profile: Option<Arc<Profile>>,
    /// When `profile` arrived, or when the last request was refused.
    at: Option<Instant>,
    /// The last request was refused.
    failed: bool,
    in_flight: bool,
    /// Bumped on every look, to find whom to forget when full.
    looked: u64,
}

/// The profiles held, by user id.
#[derive(Debug, Clone)]
pub struct ProfileBook {
    held: HashMap<String, Held>,
    fresh_for: Duration,
    retry_after: Duration,
    capacity: usize,
    looks: u64,
}

impl Default for ProfileBook {
    fn default() -> Self {
        Self::new(FRESH_FOR, RETRY_AFTER, CAPACITY)
    }
}

impl ProfileBook {
    #[must_use]
    pub fn new(fresh_for: Duration, retry_after: Duration, capacity: usize) -> Self {
        Self {
            held: HashMap::new(),
            fresh_for,
            retry_after,
            capacity: capacity.max(1),
            looks: 0,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.held.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The profile held for `user_id`, fresh or not, without counting as a look.
    #[must_use]
    pub fn peek(&self, user_id: &str) -> Option<Arc<Profile>> {
        self.held.get(user_id)?.profile.clone()
    }

    /// A card wants `user_id`'s profile at `now`.
    pub fn want(&mut self, user_id: &str, now: Instant) -> Want {
        self.looks = self.looks.wrapping_add(1);
        let looked = self.looks;
        if !self.held.contains_key(user_id) {
            self.make_room();
        }
        let (fresh_for, retry_after) = (self.fresh_for, self.retry_after);
        let held = self.held.entry(user_id.to_owned()).or_insert(Held {
            profile: None,
            at: None,
            failed: false,
            in_flight: false,
            looked,
        });
        held.looked = looked;
        let wait = if held.failed { retry_after } else { fresh_for };
        let due = held
            .at
            .is_none_or(|at| now.saturating_duration_since(at) >= wait);
        let fetch = due && !held.in_flight;
        if fetch {
            held.in_flight = true;
        }
        Want {
            show: held.profile.clone(),
            fetch,
        }
    }

    /// The request for `user_id` ended at `now`: `Some` with what arrived, `None` when it was
    /// refused. A refusal keeps any profile already held. An answer for someone forgotten
    /// meanwhile is dropped; false then.
    pub fn settle(&mut self, user_id: &str, answer: Option<Profile>, now: Instant) -> bool {
        let Some(held) = self.held.get_mut(user_id) else {
            return false;
        };
        held.in_flight = false;
        held.at = Some(now);
        held.failed = answer.is_none();
        if let Some(profile) = answer {
            held.profile = Some(Arc::new(profile));
        } else {
            tracing::debug!("profile request refused");
        }
        true
    }

    /// `user_id` changed something in a room (an `m.room.member` event), so their profile
    /// may have too: the next look asks again, still showing what is held meanwhile.
    pub fn stale(&mut self, user_id: &str) {
        if let Some(held) = self.held.get_mut(user_id) {
            held.at = None;
        }
    }

    /// Forget the person looked at longest ago, when the book is full.
    fn make_room(&mut self) {
        if self.held.len() < self.capacity {
            return;
        }
        let oldest = self
            .held
            .iter()
            .min_by_key(|(_, held)| held.looked)
            .map(|(user_id, _)| user_id.clone());
        if let Some(user_id) = oldest {
            self.held.remove(&user_id);
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    const BOB: &str = "@bob:example.org";
    const MINUTE: Duration = Duration::from_mins(1);

    fn later(start: Instant, by: Duration) -> Instant {
        start
            .checked_add(by)
            .unwrap_or_else(|| panic!("the clock ran out"))
    }

    fn named(name: &str) -> Profile {
        Profile {
            display_name: Some(name.to_owned()),
            ..Profile::default()
        }
    }

    fn book() -> ProfileBook {
        ProfileBook::new(Duration::from_mins(10), MINUTE, 3)
    }

    #[test]
    fn the_first_look_shows_nothing_and_asks() {
        let mut book = book();
        let want = book.want(BOB, Instant::now());
        assert_eq!(
            want,
            Want {
                show: None,
                fetch: true
            }
        );
    }

    #[test]
    fn only_one_request_runs_per_person() {
        let mut book = book();
        let now = Instant::now();
        assert!(book.want(BOB, now).fetch);
        assert!(!book.want(BOB, now).fetch, "the first request is still out");
    }

    #[test]
    fn a_fresh_profile_is_shown_without_asking_again() {
        let mut book = book();
        let now = Instant::now();
        book.want(BOB, now);
        assert!(book.settle(BOB, Some(named("Bob")), now));

        let want = book.want(BOB, later(now, Duration::from_mins(9)));
        assert_eq!(want.show.as_deref(), Some(&named("Bob")));
        assert!(!want.fetch);
    }

    #[test]
    fn a_stale_profile_is_still_shown_while_it_is_refreshed() {
        let mut book = book();
        let now = Instant::now();
        book.want(BOB, now);
        book.settle(BOB, Some(named("Bob")), now);

        let want = book.want(BOB, later(now, Duration::from_mins(10)));
        assert_eq!(want.show.as_deref(), Some(&named("Bob")));
        assert!(want.fetch);
    }

    #[test]
    fn a_refusal_keeps_what_was_held_and_waits_before_asking_again() {
        let mut book = book();
        let now = Instant::now();
        book.want(BOB, now);
        book.settle(BOB, Some(named("Bob")), now);
        book.stale(BOB);
        assert!(book.want(BOB, now).fetch);
        book.settle(BOB, None, now);

        let soon = book.want(BOB, later(now, Duration::from_secs(30)));
        assert_eq!(soon.show.as_deref(), Some(&named("Bob")));
        assert!(!soon.fetch, "a refused request is not repeated at once");
        assert!(book.want(BOB, later(now, MINUTE)).fetch);
    }

    #[test]
    fn a_member_change_makes_the_next_look_ask_again() {
        let mut book = book();
        let now = Instant::now();
        book.want(BOB, now);
        book.settle(BOB, Some(named("Bob")), now);

        book.stale(BOB);

        let want = book.want(BOB, now);
        assert!(want.fetch);
        assert_eq!(want.show.as_deref(), Some(&named("Bob")));
    }

    #[test]
    fn when_full_the_person_looked_at_longest_ago_is_forgotten() {
        let mut book = book();
        let now = Instant::now();
        for user in ["@a:x", "@b:x", "@c:x"] {
            book.want(user, now);
            book.settle(user, Some(named(user)), now);
        }
        book.want("@a:x", now); // a is now the most recent look

        book.want("@d:x", now);

        assert_eq!(book.len(), 3);
        assert!(
            !book.settle("@b:x", Some(named("late")), now),
            "b was forgotten"
        );
        assert!(!book.want("@a:x", now).fetch, "a is still held and fresh");
    }

    #[test]
    fn an_answer_for_someone_never_asked_about_is_dropped() {
        let mut book = book();
        assert!(!book.settle(BOB, Some(named("Bob")), Instant::now()));
        assert!(book.is_empty());
    }
}
