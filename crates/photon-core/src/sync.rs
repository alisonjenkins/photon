//! Where sync stands, and starting a failed one again, served through `SyncApi` (spec 017 T012).
//!
//! An offline sync retries by itself, so the core only reports it. A sync that stopped with an
//! error is restarted, waiting longer after each failure ([`retry_delay`]) so a homeserver that
//! keeps refusing is not hammered. [`photon_api::sync::SyncApi::poll_sync`] hands the GUI one
//! future at a time that waits and then restarts; once it ends the UI wakes, and the next poll
//! hands the next one while sync is still failed. Every GUI restarts sync the same way, with no
//! timer of its own.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_client::SyncStatus;
use photon_api::Observable;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::sync::{SyncApi, SyncConnection, SyncVm};
use tracing::Instrument;

use crate::client_port::SessionPort;
use crate::runtime::{KeyClock, shared_clock};
use crate::{Core, request_ui_wake};

/// The longest wait between two restarts of a failed sync: long enough not to hammer a
/// homeserver that keeps refusing, short enough that a fixed one is noticed soon.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// The wait before the first restart; each later one doubles it, up to [`MAX_RETRY_DELAY`].
pub const FIRST_RETRY_DELAY: Duration = Duration::from_secs(1);

/// How long to wait before restart number `attempt` (counted from 0).
#[must_use]
pub fn retry_delay(attempt: u32) -> Duration {
    1_u32
        .checked_shl(attempt)
        .and_then(|factor| FIRST_RETRY_DELAY.checked_mul(factor))
        .map_or(MAX_RETRY_DELAY, |delay| delay.min(MAX_RETRY_DELAY))
}

/// Sync as it is while it works.
fn connected(returns: u32) -> SyncVm {
    SyncVm {
        returns,
        ..SyncVm::default()
    }
}

/// What the sync service keeps between polls.
#[derive(Debug, Default)]
struct State {
    vm: SyncVm,
    /// Sync has run since sign-in, so running again means it was away in between.
    has_run: bool,
    /// A restart future is out: no second one is handed out until it ends.
    retrying: bool,
    /// Moves on each sign-out, so a restart planned before it does nothing after it.
    epoch: u64,
}

/// What the sync service shares with the restart futures it hands out.
pub struct SyncShared {
    vm: Observable<SyncVm>,
    state: Mutex<State>,
    clock: Mutex<Arc<dyn KeyClock + Send + Sync>>,
}

impl std::fmt::Debug for SyncShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncShared")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Default for SyncShared {
    fn default() -> Self {
        Self::new()
    }
}

/// A restart to run once the wait is over, as [`SyncShared::plan`] gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Planned {
    wait: Duration,
    epoch: u64,
}

impl SyncShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(SyncVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
            clock: Mutex::new(shared_clock()),
        }
    }

    pub const fn vm(&self) -> &Observable<SyncVm> {
        &self.vm
    }

    /// Wait on `clock` between restarts, in place of the platform's.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    fn clock(&self) -> Arc<dyn KeyClock + Send + Sync> {
        Arc::clone(&self.clock.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Publish `vm` if it differs from what was published, so the UI wakes only for a change.
    fn publish(&self, state: &State) {
        if *self.vm.snapshot() != state.vm {
            self.vm.publish(state.vm.clone());
        }
    }

    /// Take in a sync status.
    pub fn take(&self, status: SyncStatus) {
        tracing::info!(?status, "sync status changed");
        let mut state = self.state();
        match status {
            SyncStatus::Idle => state.vm = connected(state.vm.returns),
            SyncStatus::Running => {
                // Only the newest status is kept for us, so a short break may show as nothing
                // but a second `Running`.
                let was_away = state.has_run || state.vm.connection != SyncConnection::Connected;
                state.has_run = true;
                state.vm = connected(state.vm.returns.wrapping_add(u32::from(was_away)));
            }
            SyncStatus::Offline => state.vm.connection = SyncConnection::Offline,
            SyncStatus::Error { message } => {
                state.vm.connection = SyncConnection::Failed { message };
            }
        }
        self.publish(&state);
        drop(state);
    }

    /// Forget everything: signed out. A restart already planned does nothing.
    pub fn reset(&self) {
        let mut state = self.state();
        state.vm = SyncVm::default();
        state.has_run = false;
        state.epoch = state.epoch.wrapping_add(1);
        self.publish(&state);
        drop(state);
    }

    /// The next restart, when sync has failed and none is out yet.
    fn plan(&self) -> Option<Planned> {
        let mut state = self.state();
        if state.retrying || !matches!(state.vm.connection, SyncConnection::Failed { .. }) {
            return None;
        }
        state.retrying = true;
        Some(Planned {
            wait: retry_delay(state.vm.attempt),
            epoch: state.epoch,
        })
    }

    /// The wait is over: whether the restart still has to run. When it does, returns the
    /// number of restarts so far (for logging) and counts this one, so the next waits longer.
    fn restart_due(&self, epoch: u64) -> Option<u32> {
        let mut state = self.state();
        if state.epoch != epoch || !matches!(state.vm.connection, SyncConnection::Failed { .. }) {
            return None;
        }
        let restarted = state.vm.attempt;
        state.vm.attempt = restarted.saturating_add(1);
        self.publish(&state);
        drop(state);
        Some(restarted)
    }

    /// The restart future ended: the next poll may hand out another, so wake the UI for it.
    fn finished(&self) {
        self.state().retrying = false;
        request_ui_wake();
    }
}

impl<P: SessionPort> SyncApi for Core<P> {
    fn sync(&self) -> &Observable<SyncVm> {
        self.sync.vm()
    }

    fn poll_sync(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        while let Some(status) = self.port.poll_sync_status() {
            self.sync.take(status);
        }
        let planned = self.sync.plan()?;
        let shared = Arc::clone(&self.sync);
        let clock = shared.clock();
        // Made now, run only if sync is still failed once the wait is over.
        let restart = self.port.restart_sync();
        Some(Box::pin(
            async move {
                // Started here, on the executor: a native timer needs its runtime.
                clock.sleep(whole_ms(planned.wait)).await;
                if let Some(attempt) = shared.restart_due(planned.epoch) {
                    tracing::info!(attempt, "restarting failed sync");
                    restart.await;
                }
                shared.finished();
            }
            .instrument(tracing::info_span!("sync.retry")),
        ))
    }

    fn restart_sync(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let restart = self.port.restart_sync();
        Box::pin(restart.instrument(tracing::info_span!("sync.restart")))
    }
}

/// `duration` in whole milliseconds, saturating.
fn whole_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_delay_doubles_up_to_a_cap() {
        let delays: Vec<u64> = (0..7)
            .map(|attempt| retry_delay(attempt).as_secs())
            .collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn an_absurd_attempt_count_waits_the_cap_instead_of_overflowing() {
        assert_eq!(retry_delay(u32::MAX), MAX_RETRY_DELAY);
        assert_eq!(retry_delay(32), MAX_RETRY_DELAY);
    }

    #[test]
    fn whole_ms_saturates() {
        assert_eq!(whole_ms(Duration::from_millis(1_500)), 1_500);
        assert_eq!(whole_ms(Duration::MAX), u64::MAX);
    }

    fn failed(message: &str) -> SyncStatus {
        SyncStatus::Error {
            message: message.to_owned(),
        }
    }

    #[test]
    fn offline_is_reported_but_never_restarted() {
        let shared = SyncShared::new();
        shared.take(SyncStatus::Offline);
        assert_eq!(shared.vm().snapshot().connection, SyncConnection::Offline);
        assert_eq!(shared.plan(), None);
    }

    #[test]
    fn a_failure_plans_one_restart_at_a_time() {
        let shared = SyncShared::new();
        shared.take(failed("the server said no"));
        let planned = shared.plan().expect("a restart");
        assert_eq!(planned.wait, FIRST_RETRY_DELAY);
        assert_eq!(shared.plan(), None, "a second while the first is out");
        assert_eq!(shared.restart_due(planned.epoch), Some(0));
        shared.finished();
        let next = shared.plan().expect("the next restart");
        assert_eq!(next.wait, retry_delay(1));
        assert_eq!(shared.vm().snapshot().attempt, 1);
    }

    #[test]
    fn working_sync_clears_the_banner_and_the_attempts() {
        let shared = SyncShared::new();
        shared.take(failed("the server said no"));
        let planned = shared.plan().expect("a restart");
        assert_eq!(shared.restart_due(planned.epoch), Some(0));
        shared.take(SyncStatus::Running);
        assert_eq!(*shared.vm().snapshot(), connected(1));
        shared.take(failed("again"));
        shared.take(SyncStatus::Idle);
        assert_eq!(*shared.vm().snapshot(), connected(1));
    }

    #[test]
    fn going_offline_cancels_a_planned_restart() {
        let shared = SyncShared::new();
        shared.take(failed("the server said no"));
        let planned = shared.plan().expect("a restart");
        shared.take(SyncStatus::Offline);
        assert_eq!(shared.restart_due(planned.epoch), None);
        assert_eq!(shared.vm().snapshot().attempt, 0);
    }

    #[test]
    fn a_sign_out_cancels_a_planned_restart_even_if_sync_fails_again() {
        let shared = SyncShared::new();
        shared.take(failed("the server said no"));
        let planned = shared.plan().expect("a restart");
        shared.reset();
        assert_eq!(*shared.vm().snapshot(), SyncVm::default());
        shared.take(failed("the next account's sync"));
        assert_eq!(shared.restart_due(planned.epoch), None);
    }

    #[test]
    fn debug_shows_the_state_but_not_the_clock() {
        let shared = SyncShared::new();
        shared.take(SyncStatus::Offline);
        let shown = format!("{shared:?}");
        assert!(shown.starts_with("SyncShared"), "{shown}");
        assert!(shown.contains("Offline"), "{shown}");
        assert!(!shown.contains("clock"), "{shown}");
    }

    #[test]
    fn an_unchanged_status_publishes_nothing() {
        let shared = SyncShared::new();
        shared.take(SyncStatus::Offline);
        let version = shared.vm().version();
        shared.take(SyncStatus::Offline);
        assert_eq!(shared.vm().version(), version);
    }
}
