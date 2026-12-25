//! Locking Photon with a PIN (backlog B123).
//!
//! What proves the PIN is in the platform's secret store. That one is set, how long to wait
//! before locking, and the wrong tries are in a settings file, so the lock holds from the
//! first frame of the next start, before the secret store has answered.
//!
//! A frontend that shows the lock hands over the store with [`crate::Core::use_lock_store`];
//! until then nothing locks and no settings row offers it.

mod pin;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::Weak;
use std::time::Duration;

use photon_api::Observable;
use photon_api::app_lock::AppLockVm;
use photon_api::app_lock::PinCard;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::app_lock::PinProblem;
use photon_api::app_lock::SHORTEST_PIN;
use photon_api::session::BoxFuture;
use photon_api::session::Password;
use photon_api::settings::Row;
use photon_platform::IdleGuard;
use photon_platform::IdleWatch;
use photon_platform::SecretDeleteError;
use photon_platform::SecretStore;
use serde::Deserialize;
use serde::Serialize;

use self::pin::PinRecord;
use crate::request_ui_wake;
use crate::runtime::unix_now_ms;
use crate::settings::Setting;
use crate::settings::SettingsService;
use crate::settings::sections::notifications::OwnCall;
use crate::settings::sections::privacy;

/// Where the secret store keeps what proves the PIN.
pub const SECRET_KEY: &str = "app_lock_pin";

/// Where the PIN is kept. A page's stores stay on one thread, and the lock is told by several, so
/// a page can hand over none: the browser build has no lock.
#[cfg(not(target_arch = "wasm32"))]
pub type LockStore = Arc<dyn SecretStore>;
#[cfg(target_arch = "wasm32")]
pub type LockStore = Arc<dyn SecretStore + Send + Sync>;

/// Wrong tries in a row before Photon makes the next one wait.
const FREE_TRIES: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_mins(15);

/// How long nobody touches the computer before Photon locks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockAfter {
    OneMinute,
    FiveMinutes,
    #[default]
    FifteenMinutes,
    OneHour,
    Never,
}

impl LockAfter {
    /// Every choice with its name, in the order the settings list them.
    pub const ALL: [(Self, &str); 5] = [
        (Self::OneMinute, "1 minute"),
        (Self::FiveMinutes, "5 minutes"),
        (Self::FifteenMinutes, "15 minutes"),
        (Self::OneHour, "1 hour"),
        (Self::Never, "Never"),
    ];

    const fn wait(self) -> Option<Duration> {
        match self {
            Self::OneMinute => Some(Duration::from_mins(1)),
            Self::FiveMinutes => Some(Duration::from_mins(5)),
            Self::FifteenMinutes => Some(Duration::from_mins(15)),
            Self::OneHour => Some(Duration::from_hours(1)),
            Self::Never => None,
        }
    }
}

/// What the settings file keeps of the lock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppLockPrefs {
    pub on: bool,
    pub after: LockAfter,
    /// Tries since the last right one, so quitting Photon does not give new ones.
    wrong: u32,
    /// When the next try is read, in milliseconds since the Unix epoch.
    wait_until: u64,
}

#[cfg(test)]
impl AppLockPrefs {
    /// As kept once a PIN is set.
    pub(crate) fn with_pin() -> Self {
        Self {
            on: true,
            ..Self::default()
        }
    }
}

impl Setting for AppLockPrefs {
    const KEY: &'static str = "app-lock";
}

struct State {
    settings: Arc<SettingsService>,
    secrets: Option<LockStore>,
    desktop: Option<Arc<dyn IdleWatch>>,
    watching: Option<Watching>,
    /// Nobody has touched the computer for the chosen time.
    is_idle: bool,
    /// The user is in a call: they are there without touching anything.
    in_call: bool,
    wall_clock: fn() -> u64,
    shown: AppLockVm,
    /// Told each time Photon locks or unlocks.
    told: Option<Told>,
}

/// Hears whether Photon is locked now.
type Told = Box<dyn Fn(bool) + Send + Sync>;

/// The watch that runs, and the wait it was started with. A desktop that cannot tell gives
/// no guard.
struct Watching {
    wait: Duration,
    guard: Option<IdleGuard>,
}

/// The lock, shared with the futures that check a PIN and with the desktop's idle news.
pub struct AppLock {
    vm: Observable<AppLockVm>,
    state: Mutex<State>,
}

impl std::fmt::Debug for AppLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppLock")
            .field("shown", &self.state().shown)
            .finish_non_exhaustive()
    }
}

impl AppLock {
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<AppLockPrefs>();
        Self {
            vm: Observable::new(AppLockVm::default(), request_ui_wake),
            state: Mutex::new(State {
                settings,
                secrets: None,
                desktop: None,
                watching: None,
                is_idle: false,
                in_call: false,
                wall_clock: unix_now_ms,
                shown: AppLockVm::default(),
                told: None,
            }),
        }
    }

    pub const fn vm(&self) -> &Observable<AppLockVm> {
        &self.vm
    }

    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.state().shown.locked
    }

    /// Tell `told` each time Photon locks or unlocks. It must not ask the lock anything.
    pub(crate) fn tell(&self, told: Told) {
        self.change(|state| state.told = Some(told));
    }

    /// Keep the lock's own settings in `settings` from now on.
    pub(crate) fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<AppLockPrefs>();
        self.change(|state| state.settings = settings);
    }

    /// Keep the PIN in `secrets`, and lock now if one is set.
    pub(crate) fn use_store(self: &Arc<Self>, secrets: LockStore) {
        self.change(|state| {
            state.secrets = Some(secrets);
            state.shown.on = state.prefs().on;
            state.shown.locked = state.shown.on;
        });
        tracing::info!(locked = self.is_locked(), "app lock ready");
        self.follow_idle();
    }

    /// Learn from `desktop` when nobody is at the computer.
    pub(crate) fn use_idle_watch(self: &Arc<Self>, desktop: Arc<dyn IdleWatch>) {
        self.change(|state| {
            state.desktop = Some(desktop);
            state.watching = None;
        });
        self.follow_idle();
    }

    /// Tell the time by `wall_clock`, in milliseconds since the Unix epoch, from now on.
    pub(crate) fn use_wall_clock(&self, wall_clock: fn() -> u64) {
        self.change(|state| state.wall_clock = wall_clock);
    }

    /// This device's part in a call is `call` from now on.
    pub(crate) fn set_call(&self, call: OwnCall) {
        let in_call = call != OwnCall::None;
        if self.state().in_call != in_call {
            self.change(|state| {
                state.in_call = in_call;
                state.lock_if_left();
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn open_for_test(&self) {
        self.change(|state| state.shown.locked = false);
    }

    /// Lock now. `false` when no PIN is set.
    pub(crate) fn lock(&self) -> bool {
        let locked = self.change(|state| {
            state.lock();
            state.shown.locked
        });
        tracing::info!(locked, "locking Photon was asked for");
        locked
    }

    pub(crate) fn ask(&self, change: PinChange) {
        self.change(|state| {
            let fits = state.secrets.is_some() && change.needs_current() == state.shown.on;
            if !fits || state.shown.locked || state.shown.busy {
                tracing::debug!(?change, "PIN card not opened in this state");
                return;
            }
            state.shown.card = Some(PinCard {
                change,
                problem: None,
            });
        });
    }

    pub(crate) fn close(&self) {
        self.change(|state| {
            if !state.shown.busy {
                state.shown.card = None;
            }
        });
    }

    /// Try `pin` on the locked window.
    pub(crate) fn unlock(self: &Arc<Self>, pin: Password) -> Option<BoxFuture<()>> {
        let secrets = self.change(|state| {
            if !state.shown.locked || state.shown.busy {
                return None;
            }
            match state.take_try() {
                Ok(secrets) => Some(secrets),
                Err(problem) => {
                    state.shown.problem = Some(problem);
                    None
                }
            }
        })?;
        let shared = Arc::clone(self);
        Some(Box::pin(async move {
            let checked = check(secrets.as_ref(), &pin).await;
            shared.change(|state| {
                state.shown.busy = false;
                state.shown.problem = state.judge(checked);
                if state.shown.problem.is_none() {
                    state.shown.locked = false;
                }
            });
            tracing::info!(locked = shared.is_locked(), "a PIN was tried");
        }))
    }

    /// Do what the open card says with `entry`.
    pub(crate) fn save(self: &Arc<Self>, entry: PinEntry) -> Option<BoxFuture<()>> {
        let (change, secrets) = self.change(|state| {
            let change = state.shown.card?.change;
            if state.shown.busy {
                return None;
            }
            let ready = refuse(change, &entry).map_or_else(|| state.start_change(change), Err);
            match ready {
                Ok(secrets) => Some((change, secrets)),
                Err(problem) => {
                    state.card_problem(problem);
                    None
                }
            }
        })?;
        let shared = Arc::clone(self);
        Some(Box::pin(async move {
            let done = shared.do_change(change, &entry, secrets.as_ref()).await;
            shared.change(|state| {
                state.shown.busy = false;
                match done {
                    Ok(()) => state.shown.card = None,
                    Err(problem) => state.card_problem(problem),
                }
            });
            tracing::info!(?change, saved = done.is_ok(), "a PIN change ended");
            shared.follow_idle();
        }))
    }

    async fn do_change(
        &self,
        change: PinChange,
        entry: &PinEntry,
        secrets: &dyn SecretStore,
    ) -> Result<(), PinProblem> {
        if change.needs_current() {
            let checked = check(secrets, &entry.current).await;
            if let Some(problem) = self.change(|state| state.judge(checked)) {
                return Err(problem);
            }
        }
        if change.needs_new() {
            keep(secrets, &entry.new).await?;
            return self.change(|state| state.set_on(true));
        }
        // Off first: a PIN asked for with nothing to prove it would lock the user out.
        self.change(|state| state.set_on(false))?;
        remove(secrets).await;
        Ok(())
    }

    /// The user signed out: the lock ends with the account it kept from view. The future takes
    /// the PIN out of the secret store.
    pub(crate) fn forget(self: &Arc<Self>) -> BoxFuture<()> {
        let secrets = self.change(|state| {
            let was_on = state.shown.on;
            state.shown = AppLockVm::default();
            if !was_on {
                return None;
            }
            // Already logged; what is left asks for a PIN at the next start, and signing out
            // again ends that too.
            let _ = state.set_on(false);
            state.secrets.clone()
        });
        let shared = Arc::clone(self);
        Box::pin(async move {
            shared.follow_idle();
            if let Some(secrets) = secrets {
                remove(secrets.as_ref()).await;
            }
        })
    }

    /// Lock after `after` from now on.
    pub(crate) fn lock_after(self: &Arc<Self>, after: LockAfter) {
        self.change(|state| {
            let prefs = AppLockPrefs {
                after,
                ..state.prefs()
            };
            // It holds until the next start all the same.
            let _ = state.set_prefs(prefs);
        });
        self.follow_idle();
    }

    /// Watch for as long as the settings say, or not at all. The desktop is asked, and a watch
    /// ended, outside the lock: either may wait for a thread that is telling its news here.
    fn follow_idle(self: &Arc<Self>) {
        let (wanted, desktop, old) = {
            let mut state = self.state();
            let wanted = state
                .shown
                .on
                .then(|| state.prefs().after.wait())
                .flatten()
                .filter(|_| state.desktop.is_some());
            if state.watching.as_ref().map(|watching| watching.wait) == wanted {
                return;
            }
            state.is_idle = false;
            (wanted, state.desktop.clone(), state.watching.take())
        };
        drop(old);
        let started = wanted.zip(desktop).map(|(wait, desktop)| {
            let shared: Weak<Self> = Arc::downgrade(self);
            let news = desktop.watch(
                wait,
                Arc::new(move |idle| {
                    if let Some(shared) = shared.upgrade() {
                        shared.idle(idle);
                    }
                }),
            );
            let guard = news
                .inspect_err(|error| {
                    tracing::warn!(%error, "the desktop does not say when nobody is there");
                })
                .ok();
            Watching { wait, guard }
        });
        self.change(|state| state.watching = started);
    }

    fn idle(&self, idle: bool) {
        self.change(|state| {
            state.is_idle = idle;
            state.lock_if_left();
        });
    }

    /// The lock's rows on the privacy page.
    fn rows(state: &State) -> Vec<Row> {
        if state.secrets.is_none() {
            return Vec::new();
        }
        let about = "Keeps people at your computer out of your messages. Notifications say \
                     nothing of them while Photon is locked. It does not encrypt your files.";
        let row = Row::note(privacy::PIN, "Lock Photon with a PIN").hint(about);
        if !state.shown.on {
            return vec![row.action(privacy::SET_PIN, "Set a PIN…")];
        }
        let after = state.prefs().after;
        let selected = LockAfter::ALL
            .iter()
            .position(|(choice, _)| *choice == after)
            .unwrap_or_default();
        let blind = state.desktop.is_none()
            || state
                .watching
                .as_ref()
                .is_some_and(|watching| watching.guard.is_none());
        let when = if blind {
            "Your desktop does not tell Photon when you are away, so lock it yourself."
        } else {
            "Not during a call. Photon also locks each time it starts."
        };
        vec![
            row.action(privacy::CHANGE_PIN, "Change…")
                .action(privacy::REMOVE_PIN, "Turn off…"),
            Row::choice(
                privacy::LOCK_AFTER,
                "Lock when you are away for",
                LockAfter::ALL.map(|(_, name)| name),
                selected,
            )
            .hint(when),
            Row::note(privacy::LOCK_NOW, "Lock now").action(privacy::LOCK_NOW, "Lock"),
        ]
    }

    /// Change the state and publish what came of it, the lock held over both, so an older
    /// change cannot come out last.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let was = state.shown.locked;
        let out = change(&mut state);
        if state.shown.locked != was
            && let Some(told) = &state.told
        {
            told(state.shown.locked);
        }
        if *self.vm.snapshot().as_ref() != state.shown {
            self.vm.publish(state.shown.clone());
        }
        state
            .settings
            .show_more(privacy::PAGE.id, "app-lock", Self::rows(&state));
        drop(state);
        out
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn prefs(&self) -> AppLockPrefs {
        self.settings.value::<AppLockPrefs>().unwrap_or_default()
    }

    fn set_prefs(&self, prefs: AppLockPrefs) -> Result<(), PinProblem> {
        self.settings.set(&prefs).map(drop).map_err(|error| {
            tracing::warn!(%error, "the lock's settings were not kept");
            PinProblem::NotSaved
        })
    }

    /// Ask for a PIN, or stop; as before when that cannot be kept.
    fn set_on(&mut self, on: bool) -> Result<(), PinProblem> {
        let before = self.prefs();
        let kept = self.set_prefs(AppLockPrefs {
            on,
            after: before.after,
            ..AppLockPrefs::default()
        });
        if kept.is_err() {
            let _ = self.set_prefs(before);
        } else {
            self.shown.on = on;
        }
        kept
    }

    const fn lock(&mut self) {
        if self.shown.on {
            self.shown.locked = true;
            self.shown.problem = None;
            if !self.shown.busy {
                self.shown.card = None;
            }
        }
    }

    fn lock_if_left(&mut self) {
        if self.is_idle && !self.in_call && self.shown.on && !self.shown.locked {
            tracing::info!("nobody is at the computer; locking Photon");
            self.lock();
        }
    }

    const fn card_problem(&mut self, problem: PinProblem) {
        if let Some(card) = &mut self.shown.card {
            card.problem = Some(problem);
        }
    }

    /// Start checking a PIN. The try is counted before its answer is known, so ending Photon
    /// halfway does not save it.
    fn take_try(&mut self) -> Result<LockStore, PinProblem> {
        let secrets = self.secrets.clone().ok_or(PinProblem::NotRead)?;
        if let Some(minutes) = self.wait_left() {
            return Err(PinProblem::TooMany(minutes));
        }
        let prefs = self.prefs();
        let wrong = prefs.wrong.saturating_add(1);
        let wait = u64::try_from(wait_after(wrong).as_millis()).unwrap_or(u64::MAX);
        // It counts until the next start all the same.
        let _ = self.set_prefs(AppLockPrefs {
            wrong,
            wait_until: if wait == 0 {
                0
            } else {
                (self.wall_clock)().saturating_add(wait)
            },
            ..prefs
        });
        self.shown.busy = true;
        self.shown.problem = None;
        Ok(secrets)
    }

    fn start_change(&mut self, change: PinChange) -> Result<LockStore, PinProblem> {
        let secrets = if change.needs_current() {
            self.take_try()?
        } else {
            self.shown.busy = true;
            self.secrets.clone().ok_or(PinProblem::NotRead)?
        };
        if let Some(card) = &mut self.shown.card {
            card.problem = None;
        }
        Ok(secrets)
    }

    /// What is wrong with the try that ended, if anything. Only a wrong PIN stays counted.
    fn judge(&self, checked: Result<bool, PinProblem>) -> Option<PinProblem> {
        let prefs = self.prefs();
        match checked {
            Ok(false) => Some(
                self.wait_left()
                    .map_or(PinProblem::Wrong, PinProblem::TooMany),
            ),
            Ok(true) => {
                let _ = self.set_prefs(AppLockPrefs {
                    wrong: 0,
                    wait_until: 0,
                    ..prefs
                });
                None
            }
            Err(problem) => {
                let _ = self.set_prefs(AppLockPrefs {
                    wrong: prefs.wrong.saturating_sub(1),
                    wait_until: 0,
                    ..prefs
                });
                Some(problem)
            }
        }
    }

    /// The minutes, rounded up, until another PIN is read; `None` when one is read now.
    fn wait_left(&self) -> Option<u32> {
        let left = self.prefs().wait_until.saturating_sub((self.wall_clock)());
        let left = Duration::from_millis(left);
        // Longer than any wait there is: the computer's clock was set back.
        (!left.is_zero() && left <= LONGEST_WAIT).then(|| {
            u32::try_from(left.as_secs().div_ceil(60))
                .unwrap_or(u32::MAX)
                .max(1)
        })
    }
}

/// How long the next PIN waits after `wrong` wrong ones in a row.
fn wait_after(wrong: u32) -> Duration {
    wrong
        .checked_sub(FREE_TRIES)
        .map_or(Duration::ZERO, |more| {
            FIRST_WAIT
                .saturating_mul(2_u32.saturating_pow(more))
                .min(LONGEST_WAIT)
        })
}

/// Why `entry` is refused before anything is read, if it is.
fn refuse(change: PinChange, entry: &PinEntry) -> Option<PinProblem> {
    if !change.needs_new() {
        None
    } else if entry.new.expose().chars().count() < SHORTEST_PIN {
        Some(PinProblem::TooShort)
    } else if entry.new.expose() != entry.repeat.expose() {
        Some(PinProblem::NotSame)
    } else {
        None
    }
}

/// Whether `pin` is the one `secrets` keeps. A store that does not answer is not a wrong PIN,
/// and never a right one.
async fn check(secrets: &dyn SecretStore, pin: &Password) -> Result<bool, PinProblem> {
    let kept = secrets.get(SECRET_KEY).await.map_err(|error| {
        tracing::warn!(%error, "the PIN was not read");
        PinProblem::NotRead
    })?;
    PinRecord::read(&kept)
        .and_then(|record| record.proves(pin.expose()))
        .map_err(|error| {
            tracing::warn!(%error, "the PIN was not checked");
            PinProblem::NotRead
        })
}

async fn keep(secrets: &dyn SecretStore, pin: &Password) -> Result<(), PinProblem> {
    let record = PinRecord::of(pin.expose())
        .and_then(|record| record.secret())
        .map_err(|error| {
            tracing::warn!(%error, "the PIN was not made ready to keep");
            PinProblem::NotSaved
        })?;
    secrets.set(SECRET_KEY, record).await.map_err(|error| {
        tracing::warn!(%error, "the PIN was not kept");
        PinProblem::NotSaved
    })
}

/// Nothing asks for the PIN any more, so one that stays behind does no harm.
async fn remove(secrets: &dyn SecretStore) {
    match secrets.delete(SECRET_KEY).await {
        Ok(()) | Err(SecretDeleteError::NotFound { .. }) => {}
        Err(error) => tracing::warn!(%error, "the PIN no longer used was not deleted"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_starts_at_the_fifth_wrong_pin_and_doubles_up_to_a_quarter_of_an_hour() {
        for (wrong, seconds) in [
            (0, 0),
            (4, 0),
            (5, 30),
            (6, 60),
            (7, 120),
            (9, 480),
            (10, 900),
            (400, 900),
        ] {
            assert_eq!(wait_after(wrong), Duration::from_secs(seconds), "{wrong}");
        }
    }
}
