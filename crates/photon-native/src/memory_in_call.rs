//! Logging where resident memory sits while a call runs.
//!
//! One line at the join and one at the leave cannot say whether memory climbed steadily, in one
//! step, or came back in between. [`MemoryInCall`] writes the line of
//! [`crate::memory::log_breakdown`] once a minute for as long as it is held.

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// How often a running call's memory is logged.
const EVERY: Duration = Duration::from_mins(1);

/// Logs this process's memory once a minute until it is dropped.
#[derive(Debug)]
#[must_use = "the log stops when this is dropped"]
pub struct MemoryInCall {
    /// Nothing is ever sent: dropping it wakes the thread, which then ends.
    _held: Option<Sender<()>>,
}

impl MemoryInCall {
    /// Start logging, on a thread of its own that sleeps in between: reading the figures takes
    /// the allocator's locks.
    pub fn start() -> Self {
        if !cfg!(target_os = "linux") {
            // The figures are read from `/proc`.
            return Self { _held: None };
        }
        Self::every(EVERY, || crate::memory::log_breakdown("in the call"))
    }

    fn every(wait: Duration, log: impl Fn() + Send + 'static) -> Self {
        let (held, dropped) = channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("memory-in-call".to_owned())
            .spawn(move || {
                while matches!(dropped.recv_timeout(wait), Err(RecvTimeoutError::Timeout)) {
                    log();
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "no thread to log the call's memory on");
        }
        Self { _held: Some(held) }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::Duration;

    use super::MemoryInCall;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn it_logs_again_and_again_while_held() {
        let (log, logged) = channel();
        let _held = MemoryInCall::every(Duration::from_millis(1), move || {
            // The test may be over.
            let _ = log.send(());
        });

        for _ in 0..3 {
            logged.recv_timeout(LONG).expect("another line");
        }
    }

    #[test]
    fn dropping_it_ends_the_thread_without_waiting_for_the_next_line() {
        let (log, logged) = channel::<()>();
        let held = MemoryInCall::every(Duration::from_hours(1), move || {
            let _ = log.send(());
        });

        drop(held);

        // The thread owned the only sender, so its end closes the channel.
        assert_eq!(
            logged.recv_timeout(LONG),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}
