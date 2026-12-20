//! Reconnecting after the host's network changes, for a front end with a tokio executor.
//!
//! The platform's [`NetworkWatch`] says when the network changed. [`follow`] starts the watch
//! and gives back the task that feeds each change into the core's settle rule
//! ([`NetworkSettle`]); the caller runs it on its executor. Once the network
//! has stayed put for [`SETTLE`](photon_core::network::SETTLE) runs `settled`, which is the
//! core's [`network_settled`](photon_core::Core::network_settled): sync restarts and the call
//! reconnects. Nothing runs between changes: the task sleeps on the watch's signal, and its
//! only timer is the settle deadline.

use std::sync::Arc;

use elementium_platform::{BoxAny, BoxFuture, NetworkWatch};
use photon_core::network::{NetworkSettle, Settle};
use tokio::sync::Notify;
use tokio::time::Instant;

/// What to run once the network has settled.
pub type Settled = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;

/// The running watch and the task that acts on it.
pub struct Following {
    /// Keeps the watch running; drop it to stop.
    pub guard: BoxAny,
    /// Runs `settled` each time the network settles after a change. It never ends; run it on
    /// the executor, which drops it at shutdown.
    pub task: BoxFuture<'static, ()>,
}

impl std::fmt::Debug for Following {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Following").finish_non_exhaustive()
    }
}

/// Start `watch`, and give back the task that runs `settled` each time the network settles
/// after a change. `None` when the platform refused the watch, which leaves recovery to
/// timeouts.
#[must_use]
pub fn follow(watch: &dyn NetworkWatch, settled: Settled) -> Option<Following> {
    let changed = Arc::new(Notify::new());
    let sink = Arc::clone(&changed);
    let guard = match watch.watch(Arc::new(move || sink.notify_one())) {
        Ok(guard) => guard,
        Err(error) => {
            tracing::warn!(
                %error,
                cause = ?std::error::Error::source(&error),
                "cannot watch the network; reconnecting after a change waits for timeouts"
            );
            return None;
        }
    };
    tracing::info!("watching the network for changes");
    Some(Following {
        guard,
        task: Box::pin(settle_loop(changed, settled)),
    })
}

/// Wait for changes, and run `settled` once each burst of them has settled.
async fn settle_loop(changed: Arc<Notify>, settled: Settled) {
    let start = Instant::now();
    let mut settle = NetworkSettle::default();
    loop {
        match settle.poll(start.elapsed()) {
            Settle::Idle => {
                changed.notified().await;
                settle.changed(start.elapsed());
            }
            Settle::Wait(remaining) => {
                tokio::select! {
                    () = changed.notified() => settle.changed(start.elapsed()),
                    () = tokio::time::sleep(remaining) => {}
                }
            }
            Settle::Settled => settled().await,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use elementium_platform::{NetworkChangeSink, NetworkWatchError};
    use photon_core::network::SETTLE;

    use super::*;

    /// A watch that hands its sink to the test.
    #[derive(Default)]
    struct Hand {
        sink: Mutex<Option<NetworkChangeSink>>,
        refuse: bool,
    }

    impl Hand {
        fn change(&self) {
            (self.sink.lock().unwrap().as_ref().unwrap())();
        }
    }

    impl NetworkWatch for Hand {
        fn watch(&self, on_change: NetworkChangeSink) -> Result<BoxAny, NetworkWatchError> {
            if self.refuse {
                return Err(NetworkWatchError::Unavailable("no watch here".into()));
            }
            *self.sink.lock().unwrap() = Some(on_change);
            Ok(Box::new(()))
        }
    }

    fn counter() -> (Arc<AtomicUsize>, Settled) {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        let settled: Settled = Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        });
        (count, settled)
    }

    /// Follow `hand` with the task on the test's runtime; hold the guard.
    fn start(hand: &Hand, settled: Settled) -> BoxAny {
        let following = follow(hand, settled).unwrap();
        tokio::spawn(following.task);
        following.guard
    }

    /// Let the spawned loop run up to its next await.
    async fn turn() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_changes_settles_once_after_the_last_one() {
        let hand = Hand::default();
        let (count, settled) = counter();
        let _guard = start(&hand, settled);
        turn().await;

        hand.change();
        turn().await;
        tokio::time::advance(SETTLE / 2).await;
        hand.change();
        turn().await;
        tokio::time::advance(SETTLE / 2).await;
        turn().await;
        assert_eq!(count.load(Ordering::SeqCst), 0, "the second change pushed it out");

        tokio::time::advance(SETTLE / 2 + Duration::from_millis(1)).await;
        turn().await;
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_runs_without_a_change() {
        let hand = Hand::default();
        let (count, settled) = counter();
        let _guard = start(&hand, settled);
        tokio::time::advance(SETTLE * 10).await;
        turn().await;
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn each_settled_change_runs_again() {
        let hand = Hand::default();
        let (count, settled) = counter();
        let _guard = start(&hand, settled);
        for expected in 1..=2 {
            turn().await;
            hand.change();
            turn().await;
            tokio::time::advance(SETTLE + Duration::from_millis(1)).await;
            turn().await;
            assert_eq!(count.load(Ordering::SeqCst), expected);
        }
    }

    #[tokio::test]
    async fn a_refused_watch_gives_no_guard() {
        let hand = Hand {
            refuse: true,
            ..Hand::default()
        };
        let (_, settled) = counter();
        assert!(follow(&hand, settled).is_none());
    }
}
