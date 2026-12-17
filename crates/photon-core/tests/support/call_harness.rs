//! Driving a fake call from a core test: the call task runs on a tokio runtime over
//! [`FakeCallHarness`], and a test steers the harness and reads what the call published into
//! its [`CallShared`], the one place a front end reads from.
#![cfg(feature = "fake")]
#![allow(dead_code, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;

pub const ROOM: &str = "!call:example.test";

/// Long enough for the slowest fake call to settle; a broken call fails instead of hanging.
const DEADLINE: Duration = Duration::from_secs(8);

/// A call running over a harness, and the runtime that runs it.
pub struct Call {
    pub shared: Arc<CallShared>,
    runtime: tokio::runtime::Runtime,
}

impl Call {
    /// Joins `ROOM` over `harness` and waits until the call is connected.
    pub fn connected(harness: &FakeCallHarness) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime for the call task");
        let shared = Arc::new(CallShared::new());
        let handle = runtime.handle().clone();
        shared.wire(
            Arc::new(harness.clone()),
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
        let deadline = Instant::now() + DEADLINE;
        while Instant::now() < deadline {
            if done(&self.detail()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }
}

/// Whether `done` holds before the deadline, for state the test reads off the harness rather
/// than off the call's published detail.
pub fn wait_for(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Lets the call run for `wait`.
pub fn run_for(wait: Duration) {
    std::thread::sleep(wait);
}

impl Drop for Call {
    fn drop(&mut self) {
        let leave = self.shared.leave();
        let _ = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, leave).await });
    }
}
