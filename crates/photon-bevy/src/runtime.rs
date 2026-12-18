//! The bridge between async work and Bevy's schedule.
//!
//! Bevy systems are synchronous; Matrix, `LiveKit` and the media pipeline are async. A system
//! hands a future to [`AsyncBridge::request`] and keeps the [`Reply`] in the state the result
//! belongs to; the future runs on the async executor, and a later frame takes the result with
//! [`Reply::try_take`]. Work that reports back through its own state goes to
//! [`AsyncBridge::run`] or [`AsyncBridge::spawner`].
//!
//! The executor is [`photon_core::runtime::Executor`]: a tokio runtime natively, the page's event loop in
//! the browser. `AsyncBridge` is only the Bevy-side adapter that forwards to it.

use std::future::Future;
use std::net::SocketAddr;

use bevy::prelude::*;
use elementium_platform::MaybeSend;
use futures_channel::oneshot::{self, Canceled};

use photon_core::runtime::{Executor, LineHandler};

/// Owns the async executor.
#[derive(Resource)]
pub struct AsyncBridge {
    executor: Executor,
}

/// Where the result of [`AsyncBridge::request`] arrives. Dropping it cancels nothing on the
/// executor; the result is discarded when it comes.
#[derive(Debug)]
pub struct Reply<T>(oneshot::Receiver<T>);

impl<T> Reply<T> {
    /// The result, once it has arrived. `Ok(None)` while the future is still running.
    ///
    /// # Errors
    /// [`Canceled`] when the future will never answer: it was dropped, as when the executor
    /// shuts down, or the result was already taken.
    pub fn try_take(&mut self) -> Result<Option<T>, Canceled> {
        self.0.try_recv()
    }
}

/// The async executor could not be started.
#[derive(Debug, thiserror::Error)]
#[error("could not start the async runtime")]
pub struct RuntimeError(#[source] std::io::Error);

impl AsyncBridge {
    /// Start the executor.
    ///
    /// # Errors
    /// Returns an error if the operating system refuses the runtime's threads.
    pub fn new() -> Result<Self, RuntimeError> {
        Ok(Self {
            executor: Executor::new().map_err(RuntimeError)?,
        })
    }

    /// Run `future` on the executor and hand back a [`Reply`] that its result arrives in. The
    /// system that owns the state the result belongs to keeps the reply and takes the value
    /// with [`Reply::try_take`]; the UI is woken when it arrives.
    pub fn request<T, F>(&self, future: F) -> Reply<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + MaybeSend + 'static,
    {
        let (sender, receiver) = oneshot::channel();
        self.executor.spawn(async move {
            // A dropped reply means nobody wants the result any more, so nothing changed.
            if sender.send(future.await).is_ok() {
                elementium_platform::ui_wake::request();
            }
        });
        Reply(receiver)
    }

    /// Run `task` on the executor with no reply; its result is discarded.
    pub fn run(&self, task: impl Future<Output = ()> + MaybeSend + 'static) {
        self.executor.spawn(task);
    }

    /// A handle that spawns onto this bridge's executor, for work that reports back through
    /// its own state rather than a reply, such as a call task.
    #[must_use]
    pub fn spawner(&self) -> photon_core::runtime::Spawner {
        self.executor.spawner()
    }

    /// Listen on `addr` for newline-delimited requests, answered by `handler` on the executor.
    /// Returns the address bound.
    ///
    /// # Errors
    /// The address could not be bound, or this target cannot listen.
    pub fn serve_lines(
        &self,
        addr: SocketAddr,
        handler: LineHandler,
    ) -> std::io::Result<SocketAddr> {
        self.executor.serve_lines(addr, handler)
    }
}

/// Registers [`AsyncBridge`].
pub struct RuntimePlugin;

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        match AsyncBridge::new() {
            Ok(bridge) => {
                app.insert_resource(bridge);
            }
            Err(error) => tracing::error!(%error, "async bridge unavailable"),
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::AsyncBridge;

    #[test]
    fn run_executes_its_future() {
        let bridge = AsyncBridge::new().unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        bridge.run(async move {
            flag.store(true, Ordering::SeqCst);
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while !ran.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ran.load(Ordering::SeqCst), "run never executed its future");
    }

    #[test]
    fn a_reply_is_empty_until_the_future_finishes_then_holds_its_result() {
        let bridge = AsyncBridge::new().unwrap();
        let (go, wait) = futures_channel::oneshot::channel::<()>();
        let mut reply = bridge.request(async move {
            let _ = wait.await;
            7_u32
        });
        assert_eq!(reply.try_take(), Ok(None));

        go.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut taken = Ok(None);
        while taken == Ok(None) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            taken = reply.try_take();
        }
        assert_eq!(taken, Ok(Some(7)));
    }

    #[test]
    fn a_reply_whose_future_is_dropped_is_canceled() {
        let bridge = AsyncBridge::new().unwrap();
        let mut reply = bridge.request(std::future::pending::<u32>());
        drop(bridge);
        // The executor shuts down in the background, so the future is dropped a little later.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut taken = reply.try_take();
        while taken == Ok(None) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            taken = reply.try_take();
        }
        assert_eq!(taken, Err(futures_channel::oneshot::Canceled));
    }
}
