//! When one's own status goes away by itself (B113).
//!
//! The end is kept on this device with the status it is for. At that time the account's status
//! is read again, and taken away only if it is still that one, so nothing written since, here
//! or in another client, is lost.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_channel::oneshot;
use jiff::ToSpan as _;
use jiff::civil::{Date, Weekday};
use photon_api::profiles::{ProfileSaveFailure, StatusVm};
use photon_api::status_end::{StatusEnd, StatusEndVm};
use photon_api::{Observable, UserId};
use serde::{Deserialize, Serialize};

use crate::local_time::Clock;
use crate::profile::Status;
use crate::request_ui_wake;
use crate::runtime::unix_now_ms;
use crate::settings::sections::time::TimePrefs;
use crate::settings::{Setting, SettingsService};

const MINUTE_MS: u64 = 60_000;

/// The longest sleep before the clock is read again: a timer stands still while the computer
/// sleeps, and the clock can be set.
const LONGEST_SLEEP: Duration = Duration::from_mins(15);

/// A status this device gave the account, and when it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ending {
    user: String,
    emoji: Option<String>,
    text: Option<String>,
    /// Milliseconds since the Unix epoch.
    ends_at: u64,
}

impl Ending {
    pub fn new(user: &UserId, status: Status, ends_at: u64) -> Self {
        Self {
            user: user.as_str().to_owned(),
            emoji: status.emoji,
            text: status.text,
            ends_at,
        }
    }

    /// Whether `status` is the one that ends.
    pub fn is_of(&self, status: Option<&Status>) -> bool {
        status.is_some_and(|status| status.emoji == self.emoji && status.text == self.text)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct StatusEnds {
    ending: Option<Ending>,
}

impl Setting for StatusEnds {
    const KEY: &'static str = "status-end";
}

struct State {
    settings: Arc<SettingsService>,
    now: fn() -> u64,
    /// Dropped to stop the wait that runs.
    waiting: Option<oneshot::Sender<()>>,
}

/// The end of one's own status.
pub struct StatusEndShared {
    vm: Observable<Option<StatusEndVm>>,
    state: Mutex<State>,
}

impl std::fmt::Debug for StatusEndShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusEndShared").finish_non_exhaustive()
    }
}

/// What to wait for: the end, and what resolves when the wait is called off.
pub struct Wait {
    pub ending: Ending,
    pub called_off: oneshot::Receiver<()>,
}

impl StatusEndShared {
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<StatusEnds>();
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State {
                settings,
                now: unix_now_ms,
                waiting: None,
            }),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<StatusEndVm>> {
        &self.vm
    }

    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<StatusEnds>();
        self.state().settings = settings;
    }

    pub fn use_wall_clock(&self, now: fn() -> u64) {
        self.state().now = now;
    }

    /// When a status of `user` that is saved now with `end` goes away; `None` for never.
    ///
    /// # Errors
    /// [`ProfileSaveFailure::NotADayAhead`] when the day typed is not one.
    pub fn ends_at(
        &self,
        user: &UserId,
        end: &StatusEnd,
    ) -> Result<Option<u64>, ProfileSaveFailure> {
        let state = self.state();
        let now = (state.now)();
        if *end == StatusEnd::Kept {
            let kept = state.ending(user);
            return Ok(kept.map(|kept| kept.ends_at).filter(|end| now < *end));
        }
        let clock = state.clock();
        drop(state);
        end_of(end, now, &clock)
    }

    /// `user`'s status was saved: it is now `ending`, or one that stays.
    pub fn saved(&self, user: &UserId, ending: Option<Ending>) {
        tracing::info!(ends = ending.is_some(), "status saved");
        self.state().keep(ending);
        self.show(user);
    }

    /// The wait for the end of `user`'s status, unless there is none or it runs already.
    pub fn wait(&self, user: &UserId) -> Option<Wait> {
        self.show(user);
        let mut state = self.state();
        let ending = state.ending(user)?;
        if state
            .waiting
            .as_ref()
            .is_some_and(|wait| !wait.is_canceled())
        {
            return None;
        }
        let (waiting, called_off) = oneshot::channel();
        state.waiting = Some(waiting);
        drop(state);
        Some(Wait { ending, called_off })
    }

    /// How long to sleep before looking at the clock again; `None` once `ending` is due.
    pub fn left(&self, ending: &Ending) -> Option<Duration> {
        let now = (self.state().now)();
        let left = ending.ends_at.saturating_sub(now);
        (left > 0).then(|| Duration::from_millis(left).min(LONGEST_SLEEP))
    }

    /// Whether `ending` is still what is waited for.
    pub fn holds(&self, ending: &Ending) -> bool {
        self.state().kept().as_ref() == Some(ending)
    }

    /// `ending` has come: there is nothing more to wait for, unless a newer one took its place.
    pub fn over(&self, ending: &Ending) {
        let mut state = self.state();
        if state.kept().as_ref() == Some(ending) {
            state.keep(None);
            drop(state);
            self.vm.publish(None);
        }
    }

    /// Signed out: nothing is waited for. The end is kept, as the account keeps the status.
    pub fn stop(&self) {
        self.state().waiting = None;
        self.vm.publish(None);
    }

    fn show(&self, user: &UserId) {
        let shown = {
            let state = self.state();
            let clock = state.clock();
            state.ending(user).map(|ending| StatusEndVm {
                when: Arc::from(words(ending.ends_at, &clock)),
                status: StatusVm {
                    emoji: ending.emoji.map(Arc::from),
                    text: ending.text.map(Arc::from),
                },
            })
        };
        if *self.vm.snapshot() != shown {
            self.vm.publish(shown);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn kept(&self) -> Option<Ending> {
        self.settings.value::<StatusEnds>()?.ending
    }

    /// The end of `user`'s status.
    fn ending(&self, user: &UserId) -> Option<Ending> {
        self.kept().filter(|ending| ending.user == user.as_str())
    }

    /// Keep `ending`, and stop waiting for the one before.
    fn keep(&mut self, ending: Option<Ending>) {
        self.waiting = None;
        // One that can't be written holds until Photon stops; the service logs why.
        let _ = self.settings.set(&StatusEnds { ending });
    }

    fn clock(&self) -> Clock {
        self.settings
            .value::<TimePrefs>()
            .unwrap_or_default()
            .clock()
    }
}

/// `at` in words: the day and the time.
fn words(at: u64, clock: &Clock) -> String {
    format!("{}, {}", clock.day(at), clock.time(at))
}

/// When `end` is for a status saved at `now`; `None` for never.
fn end_of(end: &StatusEnd, now: u64, clock: &Clock) -> Result<Option<u64>, ProfileSaveFailure> {
    let after = |minutes: u64| Ok(Some(now.saturating_add(minutes.saturating_mul(MINUTE_MS))));
    let not_ahead = ProfileSaveFailure::NotADayAhead;
    let today = clock.date(now);
    let day = match end {
        StatusEnd::Kept | StatusEnd::Never => return Ok(None),
        StatusEnd::HalfHour => return after(30),
        StatusEnd::Hour => return after(60),
        StatusEnd::FourHours => return after(4 * 60),
        StatusEnd::Today => today.checked_add(1.day()).ok(),
        StatusEnd::ThisWeek => next_monday(today),
        StatusEnd::BackOn(day) => day.trim().parse().ok(),
    };
    day.filter(|day| today < *day)
        .and_then(|day| clock.start_of(day))
        .map(Some)
        .ok_or(not_ahead)
}

fn next_monday(today: Date) -> Option<Date> {
    (1..=7_i64)
        .filter_map(|days| today.checked_add(days.days()).ok())
        .find(|day| day.weekday() == Weekday::Monday)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test fails loudly")]
mod tests {
    use super::*;
    use jiff::tz::TimeZone;

    /// Thursday 24 December 2026, 14:30 UTC.
    const NOW: u64 = 1_798_122_600_000;

    fn london() -> Clock {
        Clock::new(TimeZone::get("Europe/London").expect("a zone"), false)
    }

    fn said(end: &StatusEnd) -> String {
        let clock = london();
        let at = end_of(end, NOW, &clock).expect("it is taken");
        words(at.expect("it ends"), &clock)
    }

    #[test]
    fn each_end_is_the_time_it_names() {
        assert_eq!(
            said(&StatusEnd::HalfHour),
            "Thursday 24 December 2026, 15:00"
        );
        assert_eq!(said(&StatusEnd::Hour), "Thursday 24 December 2026, 15:30");
        assert_eq!(
            said(&StatusEnd::FourHours),
            "Thursday 24 December 2026, 18:30"
        );
        assert_eq!(said(&StatusEnd::Today), "Friday 25 December 2026, 00:00");
        assert_eq!(said(&StatusEnd::ThisWeek), "Monday 28 December 2026, 00:00");
        let back = StatusEnd::BackOn(" 2027-07-05 ".to_owned());
        assert_eq!(said(&back), "Monday 5 July 2027, 00:00");
        assert_eq!(end_of(&StatusEnd::Never, NOW, &london()), Ok(None));
    }

    #[test]
    fn a_week_ends_a_week_after_a_monday() {
        let monday: Date = "2026-12-28".parse().expect("a day");
        assert_eq!(next_monday(monday), "2027-01-04".parse().ok());
    }

    #[test]
    fn a_day_that_is_none_or_not_ahead_is_refused() {
        for day in [
            "",
            "soon",
            "4 January",
            "2027-02-30",
            "2026-12-24",
            "2025-01-01",
        ] {
            let end = StatusEnd::BackOn(day.to_owned());
            assert_eq!(
                end_of(&end, NOW, &london()),
                Err(ProfileSaveFailure::NotADayAhead),
                "{day}"
            );
        }
    }
}
