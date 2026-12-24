//! Checking the recovery key, and when to remind the user to, served through `KeyCheckApi`.
//!
//! No timer runs for the reminder: each wake of the app compares two numbers.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::UserId;
use photon_api::key_check::{KeyCheckResult, KeyCheckVm, PutOff};
use serde::{Deserialize, Serialize};

use crate::request_ui_wake;
use crate::runtime::unix_now_ms;
use crate::settings::Setting;
use crate::settings::SettingsService;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// A new key is asked for soon, while the user can still change it at no cost.
const AFTER_NEW_MS: u64 = DAY_MS;
const AFTER_LATER_MS: u64 = 14 * DAY_MS;
/// Also the wait for a key this computer did not see made.
const AFTER_RIGHT_MS: u64 = 180 * DAY_MS;

/// When to ask about the recovery key of one account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Reminder {
    /// In milliseconds since the Unix epoch.
    at: u64,
    never: bool,
}

/// What the settings file keeps, by user ID.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyReminders(BTreeMap<String, Reminder>);

impl Setting for KeyReminders {
    const KEY: &'static str = "recovery-key-reminders";
}

struct State {
    settings: Arc<SettingsService>,
    wall_clock: fn() -> u64,
    /// The account looked at last, and its reminder.
    account: Option<(UserId, Option<Reminder>)>,
    /// Bumped at sign-out, so a check that ends late says nothing to the next account.
    round: u64,
    vm: KeyCheckVm,
}

/// The checks of the recovery key and the reminder.
pub struct KeyCheckShared {
    vm: Observable<KeyCheckVm>,
    state: Mutex<State>,
}

impl std::fmt::Debug for KeyCheckShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyCheckShared")
            .field("vm", &self.state().vm)
            .finish_non_exhaustive()
    }
}

/// The sign-in a check was made for.
#[derive(Debug, Clone, Copy)]
pub struct Round(u64);

impl KeyCheckShared {
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<KeyReminders>();
        Self {
            vm: Observable::new(KeyCheckVm::default(), request_ui_wake),
            state: Mutex::new(State {
                settings,
                wall_clock: unix_now_ms,
                account: None,
                round: 0,
                vm: KeyCheckVm::default(),
            }),
        }
    }

    pub const fn vm(&self) -> &Observable<KeyCheckVm> {
        &self.vm
    }

    pub(crate) fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<KeyReminders>();
        let mut state = self.state();
        state.settings = settings;
        state.account = None;
    }

    pub(crate) fn use_wall_clock(&self, clock: fn() -> u64) {
        self.state().wall_clock = clock;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state and publish what it shows, if that changed.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let before = state.vm;
        let answer = change(&mut state);
        if state.vm != before {
            self.vm.publish(state.vm);
        }
        drop(state);
        answer
    }

    /// See whether it is time to ask `user`, who `has_key` when this session holds the keys.
    pub(crate) fn look(&self, user: &UserId, has_key: bool) {
        self.change(|state| {
            let kept = state.reminder(user);
            if !has_key {
                state.vm.due = false;
                return;
            }
            let now = (state.wall_clock)();
            match kept {
                Some(reminder) => state.vm.due = !reminder.never && now >= reminder.at,
                None => state.remind(user, now.saturating_add(AFTER_RIGHT_MS), false),
            }
        });
    }

    /// `user` has a new key, which nobody has checked.
    pub(crate) fn new_key(&self, user: &UserId) {
        self.change(|state| {
            let at = (state.wall_clock)().saturating_add(AFTER_NEW_MS);
            state.remind(user, at, false);
            state.vm.result = None;
        });
    }

    pub(crate) fn put_off(&self, user: &UserId, how: PutOff) {
        self.change(|state| {
            let at = (state.wall_clock)().saturating_add(AFTER_LATER_MS);
            state.remind(user, at, how == PutOff::Forever);
        });
    }

    /// Start a check; `None` while one runs.
    pub(crate) fn begin(&self) -> Option<Round> {
        self.change(|state| {
            if state.vm.busy {
                return None;
            }
            state.vm.busy = true;
            state.vm.result = None;
            Some(Round(state.round))
        })
    }

    /// The check that began as `round` for `user` ended.
    pub(crate) fn finish(&self, round: Round, user: &UserId, result: KeyCheckResult) {
        self.change(|state| {
            if state.round != round.0 {
                return;
            }
            state.vm.busy = false;
            state.vm.result = Some(result);
            if result == KeyCheckResult::Right {
                let never = state.reminder(user).is_some_and(|reminder| reminder.never);
                let at = (state.wall_clock)().saturating_add(AFTER_RIGHT_MS);
                state.remind(user, at, never);
            }
        });
    }

    /// Say why nothing was started, unless a check runs.
    pub(crate) fn refuse(&self, result: KeyCheckResult) {
        self.change(|state| {
            if !state.vm.busy {
                state.vm.result = Some(result);
            }
        });
    }

    pub(crate) fn clear(&self) {
        self.change(|state| state.vm.result = None);
    }

    /// The account signed out.
    pub(crate) fn forget(&self) {
        self.change(|state| {
            state.round = state.round.wrapping_add(1);
            state.account = None;
            state.vm = KeyCheckVm::default();
        });
    }
}

impl State {
    /// When to ask `user`, read from the settings once for each account.
    fn reminder(&mut self, user: &UserId) -> Option<Reminder> {
        if let Some((account, reminder)) = &self.account
            && account == user
        {
            return *reminder;
        }
        let kept = self.settings.value::<KeyReminders>().unwrap_or_default();
        let reminder = kept.0.get(user.as_str()).copied();
        self.account = Some((user.clone(), reminder));
        reminder
    }

    fn remind(&mut self, user: &UserId, at: u64, never: bool) {
        let reminder = Reminder { at, never };
        self.account = Some((user.clone(), Some(reminder)));
        self.vm.due = false;
        let mut kept = self.settings.value::<KeyReminders>().unwrap_or_default();
        kept.0.insert(user.as_str().to_owned(), reminder);
        if let Err(error) = self.settings.set(&kept) {
            tracing::warn!(%error, "the reminder about the recovery key is not kept");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// One clock for each test: they run at the same time.
    macro_rules! clock {
        ($now:ident) => {
            static $now: AtomicU64 = AtomicU64::new(1_000);
        };
    }

    fn shared(settings: &Arc<SettingsService>, clock: fn() -> u64) -> KeyCheckShared {
        let shared = KeyCheckShared::new(Arc::clone(settings));
        shared.use_wall_clock(clock);
        shared
    }

    fn settings() -> Arc<SettingsService> {
        Arc::new(SettingsService::in_memory(|| {}))
    }

    fn later(now: &AtomicU64, by: u64) {
        now.fetch_add(by, Ordering::Relaxed);
    }

    fn check(shared: &KeyCheckShared, user: &UserId, result: KeyCheckResult) {
        let round = shared.begin();
        assert!(round.is_some(), "a check runs already");
        if let Some(round) = round {
            shared.finish(round, user, result);
        }
    }

    fn is_due(shared: &KeyCheckShared, user: &UserId) -> bool {
        shared.look(user, true);
        shared.vm().snapshot().due
    }

    #[test]
    fn a_new_key_is_asked_for_after_a_day_and_a_right_one_after_half_a_year() {
        clock!(NOW);
        let ada = UserId::new("@ada:example.org");
        let shared = shared(&settings(), || NOW.load(Ordering::Relaxed));
        shared.new_key(&ada);
        assert!(!is_due(&shared, &ada));
        later(&NOW, AFTER_NEW_MS);
        assert!(is_due(&shared, &ada));

        check(&shared, &ada, KeyCheckResult::Wrong);
        assert!(is_due(&shared, &ada), "a wrong key is no check");
        check(&shared, &ada, KeyCheckResult::Right);
        assert!(!shared.vm().snapshot().due);
        later(&NOW, AFTER_RIGHT_MS.saturating_sub(1));
        assert!(!is_due(&shared, &ada));
        later(&NOW, 1);
        assert!(is_due(&shared, &ada));
    }

    #[test]
    fn a_key_made_elsewhere_is_asked_for_half_a_year_after_it_is_first_seen() {
        clock!(NOW);
        let ada = UserId::new("@ada:example.org");
        let shared = shared(&settings(), || NOW.load(Ordering::Relaxed));
        assert!(!is_due(&shared, &ada));
        later(&NOW, AFTER_RIGHT_MS);
        assert!(is_due(&shared, &ada));
        shared.look(&ada, false);
        assert!(!shared.vm().snapshot().due, "no key, nothing to ask");
    }

    #[test]
    fn putting_it_off_is_kept_for_that_account_alone() {
        clock!(NOW);
        let clock = || NOW.load(Ordering::Relaxed);
        let (ada, bob) = (UserId::new("@ada:a.org"), UserId::new("@bob:b.org"));
        let kept = settings();
        let first = shared(&kept, clock);
        first.new_key(&ada);
        first.put_off(&ada, PutOff::Later);
        later(&NOW, AFTER_LATER_MS);
        assert!(is_due(&first, &ada));
        first.put_off(&ada, PutOff::Forever);
        first.new_key(&bob);

        later(&NOW, AFTER_RIGHT_MS);
        let again = shared(&kept, clock);
        assert!(!is_due(&again, &ada));
        assert!(is_due(&again, &bob));
        again.forget();
        assert!(!again.vm().snapshot().due);
    }
}
