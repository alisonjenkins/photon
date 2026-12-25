//! Driving a fake call from a core test: the call task runs on a tokio runtime over
//! [`FakeCallHarness`], and a test steers the harness and reads what the call published into
//! its [`CallShared`], the one place a front end reads from.
#![cfg(feature = "fake")]
#![allow(dead_code, clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::CallBuilder;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;

pub const ROOM: &str = "!call:example.test";

/// Long enough for the slowest fake call to settle; a broken call fails instead of hanging.
/// The runtime's clock is paused, so this is virtual time and costs no real wait.
const DEADLINE: Duration = Duration::from_secs(8);

/// How often a wait looks again, in virtual time.
const LOOK_EVERY: Duration = Duration::from_millis(2);

thread_local! {
    /// The runtime of the call this test thread is driving, for the free `wait_for`/`run_for`.
    static RUNTIME: RefCell<Option<Rc<tokio::runtime::Runtime>>> = const { RefCell::new(None) };
}

fn current_runtime() -> Rc<tokio::runtime::Runtime> {
    RUNTIME
        .with_borrow(Clone::clone)
        .expect("a call is running on this thread")
}

/// A call running over a harness, and the runtime that runs it.
pub struct Call {
    pub shared: Arc<CallShared>,
    runtime: Rc<tokio::runtime::Runtime>,
}

impl Call {
    /// Joins `ROOM` over `harness` and waits until the call is connected.
    pub fn connected(harness: &FakeCallHarness) -> Self {
        Self::built_by(Arc::new(harness.clone()))
    }

    /// Joins `ROOM` over the call `builder` makes and waits until it is connected.
    pub fn built_by(builder: Arc<dyn CallBuilder>) -> Self {
        Self::of(Arc::new(CallShared::new()), builder)
    }

    /// The same in a core's own call service `shared`, which nothing was wired to yet.
    pub fn of(shared: Arc<CallShared>, builder: Arc<dyn CallBuilder>) -> Self {
        // One thread and a paused clock: timers fire in order when the call has nothing else
        // to do, so a wait of seconds takes no real time and a test is deterministic.
        let runtime = Rc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .expect("a runtime for the call task"),
        );
        RUNTIME.with_borrow_mut(|slot| *slot = Some(Rc::clone(&runtime)));
        let handle = runtime.handle().clone();
        shared.wire(
            builder,
            Arc::new(move |task| {
                handle.spawn(task);
            }),
        );
        shared.start(ROOM).expect("the call starts");
        let call = Self { shared, runtime };
        assert!(
            call.run_until(|d| d.call.state == CallState::Connected),
            "the call never connected"
        );
        call
    }

    pub fn detail(&self) -> CallDetail {
        self.shared.detail().1
    }

    pub fn send(&self, request: CallControlRequest) {
        self.shared.send(request);
    }

    /// Whether `done` holds of what the call reports before the deadline.
    pub fn run_until(&self, done: impl Fn(&CallDetail) -> bool) -> bool {
        self.run_until_elapsed(done).is_some()
    }

    /// How long, in the call's virtual time, until `done` held of what the call reports; `None`
    /// when it did not before the deadline.
    pub fn run_until_elapsed(&self, done: impl Fn(&CallDetail) -> bool) -> Option<Duration> {
        look_until(&self.runtime, || done(&self.detail()))
    }
}

fn look_until(runtime: &tokio::runtime::Runtime, done: impl Fn() -> bool) -> Option<Duration> {
    runtime.block_on(async {
        let start = Instant::now();
        while start.elapsed() < DEADLINE {
            if done() {
                return Some(start.elapsed());
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
        None
    })
}

/// Whether `done` holds before the deadline, for state the test reads off the harness rather
/// than off the call's published detail.
pub fn wait_for(done: impl Fn() -> bool) -> bool {
    look_until(&current_runtime(), done).is_some()
}

/// Lets the call run for `wait` of its virtual time.
pub fn run_for(wait: Duration) {
    current_runtime().block_on(async { tokio::time::sleep(wait).await });
}

impl Drop for Call {
    fn drop(&mut self) {
        let leave = self.shared.leave();
        let _ = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, leave).await });
    }
}
