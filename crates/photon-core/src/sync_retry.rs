//! How a frontend reports sync and starts a failed one again.
//!
//! An offline sync retries by itself, so the frontend only reports it. A sync that stopped with
//! an error is restarted, waiting longer after each failure so a homeserver that keeps refusing
//! is not hammered. Every frontend restarts it the same way, so the bookkeeping lives here: the
//! frontend feeds in each [`SyncStatus`] and the time, and shows [`banner_text`].

use std::time::Duration;

use elementium_client::SyncStatus;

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

/// Where sync stands, as the connection banner shows it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum SyncConnection {
    /// Syncing, or not signed in: no banner.
    #[default]
    Connected,
    /// The homeserver cannot be reached; sync keeps trying by itself.
    Offline,
    /// Sync stopped with an error; the frontend starts it again after [`retry_delay`].
    Failed { message: String },
}

/// The restarts of a failed sync.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncRetry {
    /// Restarts since sync last worked.
    pub attempt: u32,
    /// When the next restart is due, on the frontend's clock; `None` when none is planned.
    pub due: Option<Duration>,
}

/// What the banner says, or `None` when it is hidden.
#[must_use]
pub fn banner_text(connection: &SyncConnection) -> Option<String> {
    match connection {
        SyncConnection::Connected => None,
        SyncConnection::Offline => Some("Can't reach the homeserver. Reconnecting…".to_owned()),
        SyncConnection::Failed { message } => Some(format!("Sync stopped: {message}. Retrying…")),
    }
}

/// The connection and the restarts of a failed sync, advanced by sync statuses and the clock.
///
/// Times are the frontend's own monotonic clock, as a [`Duration`] since it started.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncMonitor {
    connection: SyncConnection,
    retry: SyncRetry,
}

impl SyncMonitor {
    /// Where sync stands.
    #[must_use]
    pub const fn connection(&self) -> &SyncConnection {
        &self.connection
    }

    /// The restarts of a failed sync.
    #[must_use]
    pub const fn retry(&self) -> &SyncRetry {
        &self.retry
    }

    /// Forget everything: signed out, or sync works.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Take in a new sync status at time `now`.
    pub fn on_status(&mut self, status: SyncStatus, now: Duration) {
        match status {
            SyncStatus::Idle | SyncStatus::Running => self.reset(),
            SyncStatus::Offline => {
                self.connection = SyncConnection::Offline;
                self.retry.due = None;
            }
            SyncStatus::Error { message } => {
                self.connection = SyncConnection::Failed { message };
                if self.retry.due.is_none() {
                    self.retry.due = Some(now.saturating_add(retry_delay(self.retry.attempt)));
                }
            }
        }
    }

    /// How long until the planned restart, so the frontend can wake for it even if nothing else
    /// happens until then; `None` when sync has not failed.
    #[must_use]
    pub const fn wake_in(&self, now: Duration) -> Option<Duration> {
        match (&self.connection, self.retry.due) {
            (SyncConnection::Failed { .. }, Some(due)) => Some(due.saturating_sub(now)),
            _ => None,
        }
    }

    /// Whether the failed sync must be restarted now. When it must, returns the number of
    /// restarts so far (for logging) and plans the next one a longer wait away.
    pub fn restart_due(&mut self, now: Duration) -> Option<u32> {
        if !matches!(self.connection, SyncConnection::Failed { .. })
            || self.retry.due.is_none_or(|due| now < due)
        {
            return None;
        }
        let restarted = self.retry.attempt;
        self.retry.attempt = restarted.saturating_add(1);
        // Still failed after this restart means the next one waits longer.
        self.retry.due = Some(now.saturating_add(retry_delay(self.retry.attempt)));
        Some(restarted)
    }
}

#[cfg(test)]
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

    const fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn failed(message: &str) -> SyncStatus {
        SyncStatus::Error {
            message: message.to_owned(),
        }
    }

    #[test]
    fn the_banner_is_hidden_unless_sync_is_lost() {
        assert_eq!(banner_text(&SyncConnection::Connected), None);
        assert!(banner_text(&SyncConnection::Offline).is_some());
        let line = banner_text(&SyncConnection::Failed {
            message: "the server said no".to_owned(),
        });
        assert!(line.is_some_and(|line| line.contains("the server said no")));
    }

    #[test]
    fn offline_is_reported_but_never_restarted() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(SyncStatus::Offline, secs(0));
        assert_eq!(monitor.connection(), &SyncConnection::Offline);
        assert_eq!(monitor.wake_in(secs(0)), None);
        assert_eq!(monitor.restart_due(secs(10_000)), None);
    }

    #[test]
    fn a_failed_sync_is_restarted_after_the_first_delay() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(failed("the server said no"), secs(5));
        assert!(matches!(
            monitor.connection(),
            SyncConnection::Failed { .. }
        ));
        assert_eq!(monitor.wake_in(secs(5)), Some(FIRST_RETRY_DELAY));
        assert_eq!(monitor.restart_due(secs(5)), None);
        assert_eq!(monitor.restart_due(secs(6)), Some(0));
    }

    #[test]
    fn a_sync_that_keeps_failing_waits_longer_before_each_restart() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(failed("still broken"), secs(0));
        assert_eq!(monitor.restart_due(secs(1)), Some(0));
        // The second restart waits two seconds more, and a repeated error does not move it.
        monitor.on_status(failed("still broken"), secs(2));
        assert_eq!(monitor.restart_due(secs(2)), None);
        assert_eq!(monitor.restart_due(secs(3)), Some(1));
        assert_eq!(monitor.retry().attempt, 2);
        assert_eq!(monitor.retry().due, Some(secs(7)));
    }

    #[test]
    fn working_sync_clears_the_banner_and_the_attempts() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(failed("the server said no"), secs(0));
        assert_eq!(monitor.restart_due(secs(1)), Some(0));
        monitor.on_status(SyncStatus::Running, secs(1));
        assert_eq!(monitor, SyncMonitor::default());
        assert_eq!(monitor.restart_due(secs(100)), None);
    }

    #[test]
    fn going_offline_cancels_a_planned_restart() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(failed("the server said no"), secs(0));
        monitor.on_status(SyncStatus::Offline, secs(0));
        assert_eq!(monitor.restart_due(secs(100)), None);
    }

    #[test]
    fn reset_forgets_a_lost_connection() {
        let mut monitor = SyncMonitor::default();
        monitor.on_status(SyncStatus::Offline, secs(0));
        monitor.reset();
        assert_eq!(monitor.connection(), &SyncConnection::Connected);
    }
}
