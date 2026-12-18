//! The bridge between async work and Bevy's schedule.
//!
//! Bevy systems are synchronous; Matrix, `LiveKit` and the media pipeline are async. A system
//! hands a future to [`AsyncBridge::spawn`] and names a callback; the future runs on the
//! async executor, and when it finishes its result waits in a channel until
//! [`apply_completions`] runs the callback on the Bevy side with `&mut World`.
//!
//! The executor is [`photon_core::runtime::Executor`]: a tokio runtime natively, the page's event loop in
//! the browser. `AsyncBridge` is only the Bevy-side adapter: it forwards to that executor and
//! hands completions back to the schedule. The `FnOnce(&mut World)` completions stay until the
//! last bridge caller moves to a core contract call (spec 016 steps 5 to 14).

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};

use bevy::prelude::*;
use elementium_platform::MaybeSend;
use futures_channel::oneshot::{self, Canceled};

use photon_core::runtime::{Executor, LineHandler};

/// Runs on the Bevy side with the finished future's result.
type Completion = Box<dyn FnOnce(&mut World) + Send>;

/// Owns the async executor and the channel its results come back on.
#[derive(Resource)]
pub struct AsyncBridge {
    executor: Executor,
    sender: Sender<Completion>,
    receiver: Mutex<Receiver<Completion>>,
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
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            executor: Executor::new().map_err(RuntimeError)?,
            sender,
            receiver: Mutex::new(receiver),
        })
    }

    /// Run `future` on the executor, then `on_done(result, world)` on the Bevy side during
    /// the next [`apply_completions`] after it finishes.
    pub fn spawn<T, F>(&self, future: F, on_done: impl FnOnce(T, &mut World) + Send + 'static)
    where
        T: Send + 'static,
        F: Future<Output = T> + MaybeSend + 'static,
    {
        let sender = self.sender.clone();
        let task = async move {
            let result = future.await;
            let completion: Completion = Box::new(move |world| on_done(result, world));
            // The receiver lives as long as the bridge; a closed channel means the app is
            // shutting down and nobody is left to hear the result.
            if sender.send(completion).is_ok() {
                // The UI draws only when something changed; this result is a change.
                elementium_platform::ui_wake::request();
            }
        };
        self.executor.spawn(task);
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

    /// Run `task` on the executor with no completion; its result is discarded.
    pub fn run(&self, task: impl Future<Output = ()> + MaybeSend + 'static) {
        self.executor.spawn(task);
    }

    /// A handle that spawns onto this bridge's executor, for work that reports back through
    /// its own state rather than a completion, such as a call task.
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

    fn drain(&self) -> Vec<Completion> {
        // A poisoned lock only means another system panicked mid-drain; the queue is intact.
        let receiver = self
            .receiver
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        receiver.try_iter().collect()
    }
}

/// Run every completion that has arrived since the last frame.
pub fn apply_completions(world: &mut World) {
    let Some(bridge) = world.get_resource::<AsyncBridge>() else {
        return;
    };
    for completion in bridge.drain() {
        completion(world);
    }
}

/// Registers [`AsyncBridge`] and the system that delivers its results.
pub struct RuntimePlugin;

impl Plugin for RuntimePlugin {
    fn build(&self, app: &mut App) {
        match AsyncBridge::new() {
            Ok(bridge) => {
                app.insert_resource(bridge)
                    .add_systems(First, apply_completions);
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
    fn run_executes_future_without_queuing_a_completion() {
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
        assert!(bridge.drain().is_empty(), "run queued a World completion");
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
        assert!(
            bridge.drain().is_empty(),
            "request queued a World completion"
        );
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
